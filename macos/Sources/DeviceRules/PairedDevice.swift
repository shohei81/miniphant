import Foundation

/// A device as one machine lists it.
public struct ListedDevice: Equatable, Sendable {
    public enum Kind: Hashable, Sendable {
        case phone, tablet, computer
    }

    public let name: String
    public let kind: Kind
    /// May send prompts and keys; otherwise it can only watch.
    public let control: Bool
    /// When it was last connected; `nil` when it never was.
    public let lastSeen: Date?
    public let connected: Bool

    public init(name: String, kind: Kind, control: Bool, lastSeen: Date?, connected: Bool) {
        self.name = name
        self.kind = kind
        self.control = control
        self.lastSeen = lastSeen
        self.connected = connected
    }
}

/// A machine as far as the list of devices names it.
public struct DeviceMachine: Hashable, Sendable {
    public let id: UUID
    public let name: String

    public init(id: UUID, name: String) {
        self.id = id
        self.name = name
    }
}

/// A device and every machine it may reach.
public struct PairedDevice: Identifiable, Equatable, Sendable {
    public let name: String
    public let kind: ListedDevice.Kind
    /// In the order of the machines.
    public private(set) var machines: [DeviceMachine]
    /// It may type on one of them at least.
    public private(set) var control: Bool
    public private(set) var lastSeen: Date?
    public private(set) var connected: Bool

    public var id: String { "\(kind)/\(name)" }

    /// The devices of all machines in one list, those that are connected
    /// first, then the one seen last. Machines know a device by its name
    /// alone, so what has the same name and is the same kind of thing on two
    /// of them is one device.
    public static func merging(
        _ lists: [(machine: DeviceMachine, devices: [ListedDevice])]
    ) -> [PairedDevice] {
        var merged: [PairedDevice] = []
        for (machine, devices) in lists {
            for device in devices {
                if let at = merged.firstIndex(where: {
                    $0.name == device.name && $0.kind == device.kind
                }) {
                    merged[at].machines.append(machine)
                    merged[at].control = merged[at].control || device.control
                    merged[at].connected = merged[at].connected || device.connected
                    merged[at].lastSeen = [merged[at].lastSeen, device.lastSeen]
                        .compactMap { $0 }.max()
                } else {
                    merged.append(
                        PairedDevice(
                            name: device.name, kind: device.kind, machines: [machine],
                            control: device.control, lastSeen: device.lastSeen,
                            connected: device.connected))
                }
            }
        }
        return merged.sorted { a, b in
            if a.connected != b.connected { return a.connected }
            let (seenA, seenB) = (a.lastSeen ?? .distantPast, b.lastSeen ?? .distantPast)
            return seenA == seenB ? a.name < b.name : seenA > seenB
        }
    }

    /// Where it may go, as its second line says it: `mac-mini, studio`.
    public func reach(japanese: Bool = false) -> String {
        let names = machines.map(\.name).joined(separator: ", ")
        if control { return names }
        return japanese ? "\(names) · 表示のみ" : "\(names) · only watches"
    }

    /// `Connected`, or when it last was: `Yesterday`, `3 weeks ago`.
    public func presence(now: Date, japanese: Bool = false) -> String {
        if connected { return japanese ? "接続中" : "Connected" }
        guard let lastSeen else { return japanese ? "未接続" : "Never connected" }
        if now.timeIntervalSince(lastSeen) < 60 { return japanese ? "たった今" : "Just now" }
        let relative = RelativeDateTimeFormatter()
        relative.locale = Locale(identifier: japanese ? "ja_JP" : "en_US_POSIX")
        relative.unitsStyle = .full
        relative.dateTimeStyle = .named
        let text = relative.localizedString(for: lastSeen, relativeTo: now)
        return japanese
            ? text.replacingOccurrences(of: " ", with: "")
            : text.prefix(1).uppercased() + text.dropFirst()
    }
}

/// Why `name` cannot be a device's new name, or `nil` when it can. `taken`
/// holds the names of the other devices.
public func deviceNameProblem(_ name: String, taken: Set<String>, japanese: Bool = false)
    -> String?
{
    if name.isEmpty { return japanese ? "名前を入力してください" : "Give the device a name" }
    if name.hasPrefix("-") {
        return japanese
            ? "デバイス名を「-」で始めることはできません" : "A device's name cannot start with “-”"
    }
    if taken.contains(name) {
        return japanese
            ? "「\(name)」という名前のデバイスがすでにあります" : "Another device is called “\(name)”"
    }
    return nil
}

/// Since when a machine does not answer: the time today, the weekday within
/// six days, else the date. `nil` when it never answered here.
public func noAnswerText(
    since: Date?, now: Date, calendar: Calendar = .current, japanese: Bool = false
) -> String {
    guard let since else { return japanese ? "応答なし" : "No answer" }
    let days =
        calendar.dateComponents(
            [.day], from: calendar.startOfDay(for: since), to: calendar.startOfDay(for: now)
        ).day ?? 0
    let format = DateFormatter()
    format.calendar = calendar
    format.timeZone = calendar.timeZone
    format.locale = Locale(identifier: japanese ? "ja_JP" : "en_US_POSIX")
    format.dateFormat =
        switch days {
        case ...0: "H:mm"
        case 1...6: "EEEE"
        default: japanese ? "M月d日" : "MMM d"
        }
    let at = format.string(from: since)
    return japanese ? "\(at)から応答なし" : "No answer since \(at)"
}
