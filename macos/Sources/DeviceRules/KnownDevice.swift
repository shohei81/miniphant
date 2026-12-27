import Foundation

/// A device as one machine lists it.
public struct ListedDevice: Equatable, Sendable {
    public enum Kind: Hashable, Sendable {
        case phone, tablet, computer
    }

    public let name: String
    public let kind: Kind
    /// The same on every machine; `nil` when the machine does not know it.
    public let key: String?
    /// Which machine it is itself, when Miniphant runs on it as one.
    public let machine: String?
    /// May send prompts and keys; otherwise it can only watch.
    public let control: Bool
    /// When it was last connected; `nil` when it never was.
    public let lastSeen: Date?
    public let connected: Bool

    public init(
        name: String, kind: Kind, key: String? = nil, machine: String? = nil, control: Bool,
        lastSeen: Date?, connected: Bool
    ) {
        self.name = name
        self.kind = kind
        self.key = key
        self.machine = machine
        self.control = control
        self.lastSeen = lastSeen
        self.connected = connected
    }
}

/// A machine of the app.
public struct DeviceMachine: Hashable, Sendable {
    public let id: UUID
    public let name: String
    /// What tells it from every other machine, by its certificate.
    public let identity: String?
    /// It is this very computer.
    public let isHere: Bool

    public init(id: UUID, name: String, identity: String? = nil, isHere: Bool = false) {
        self.id = id
        self.name = name
        self.identity = identity
        self.isHere = isHere
    }
}

/// One of the user's other devices, as they know each other.
public struct MemberDevice: Equatable, Sendable {
    public let id: String
    public let name: String
    public let kind: ListedDevice.Kind
    /// `ListedDevice.key` on every machine.
    public let key: String
    /// The machine it says it runs on.
    public let machine: String?
    /// The device that let it in, and when.
    public let letInBy: String?
    public let since: Date?

    public init(
        id: String, name: String, kind: ListedDevice.Kind, key: String, machine: String? = nil,
        letInBy: String? = nil, since: Date? = nil
    ) {
        self.id = id
        self.name = name
        self.kind = kind
        self.key = key
        self.machine = machine
        self.letInBy = letInBy
        self.since = since
    }
}

/// A computer or phone of the user's, however it is connected with this one:
/// its sessions may show here, and it may use machines.
public struct KnownDevice: Identifiable, Equatable, Sendable {
    /// A machine it may use.
    public struct Use: Equatable, Sendable {
        public let machine: DeviceMachine
        /// What that machine calls it.
        public let name: String
        /// May type; otherwise it can only watch.
        public let control: Bool
    }

    public let id: String
    public let name: String
    public let kind: ListedDevice.Kind
    /// The machine it is itself, when the app has it.
    public let machine: DeviceMachine?
    /// In the order of the machines.
    public private(set) var uses: [Use] = []
    public private(set) var lastSeen: Date?
    public private(set) var connected = false
    /// It is one of the user's, which have all machines.
    public private(set) var member: MemberDevice?
    /// All of the user's devices have the machine it is.
    public private(set) var isShared = false
    fileprivate var key: String?

    /// It stays with the user's other devices when it is taken off this one.
    public var staysWithOthers: Bool { member != nil || isShared }

    /// One for each device, those that are connected first, then the one seen
    /// last. `reached` are the machines the app is connected to now. What is
    /// known by its key, or by the machine it is, is never told by its name: two
    /// things can have the same one. Only where a machine is too old to know
    /// the key, the same name of the same kind of thing is one device.
    /// `members` are the user's devices but this one, `shared` the identities
    /// of the machines all of them have.
    public static func all(
        machines: [DeviceMachine], reached: Set<UUID>,
        lists: [(machine: DeviceMachine, devices: [ListedDevice])],
        members: [MemberDevice] = [], shared: Set<String> = []
    ) -> [KnownDevice] {
        let here = machines.first(where: \.isHere)?.identity
        var all = machines.filter { !$0.isHere }.map { machine in
            var known = KnownDevice(
                id: machine.id.uuidString, name: machine.name, kind: .computer, machine: machine)
            known.connected = reached.contains(machine.id)
            known.isShared = machine.identity.map(shared.contains) ?? false
            return known
        }
        for (machine, devices) in lists {
            // This computer itself needs no permission to use anything.
            for device in devices where device.machine == nil || device.machine != here {
                let at =
                    all.firstIndex { $0.isSame(as: device) }
                    ?? {
                        all.append(
                            KnownDevice(
                                id: device.key ?? "\(device.kind)/\(device.name)",
                                name: device.name, kind: device.kind, machine: nil))
                        return all.count - 1
                    }()
                all[at].key = all[at].key ?? device.key
                all[at].uses.append(
                    Use(machine: machine, name: device.name, control: device.control))
                all[at].connected = all[at].connected || device.connected
                all[at].lastSeen = [all[at].lastSeen, device.lastSeen].compactMap { $0 }.max()
            }
        }
        // Each has a row of its own, whatever machine it says it runs on: a
        // stolen one would hide so. What the hubs know it by comes first.
        var unlisted: [MemberDevice] = []
        for member in members {
            if let at = all.firstIndex(where: { $0.key == member.key }) {
                all[at].member = member
            } else {
                unlisted.append(member)
            }
        }
        for member in unlisted {
            let at = all.firstIndex {
                $0.member == nil && member.machine != nil && $0.machine?.identity == member.machine
            }
            if let at {
                all[at].member = member
            } else {
                var known = KnownDevice(
                    id: member.key, name: member.name, kind: member.kind, machine: nil)
                known.member = member
                all.append(known)
            }
        }
        return all.sorted { a, b in
            if a.connected != b.connected { return a.connected }
            let (seenA, seenB) = (a.lastSeen ?? .distantPast, b.lastSeen ?? .distantPast)
            return seenA == seenB ? a.name < b.name : seenA > seenB
        }
    }

    private func isSame(as device: ListedDevice) -> Bool {
        if let identity = device.machine, let machine { return machine.identity == identity }
        if let key, let other = device.key { return key == other }
        return machine == nil && name == device.name && kind == device.kind
    }

    /// What it may do and shows, as its second line says it. `shows`: its
    /// sessions are among those of the app.
    public func rights(shows: Bool, japanese: Bool = false) -> String {
        var parts: [String] = []
        if shows { parts.append(japanese ? "セッションをここに表示" : "Its sessions show here") }
        if member != nil {
            parts.append(
                japanese ? "すべてのマシンを操作可能" : "Opens the sessions of all your machines")
        } else if let here = uses.first(where: \.machine.isHere) {
            parts.append(
                here.control
                    ? (japanese ? "このMacを操作可能" : "May use this Mac")
                    : (japanese ? "このMacを表示のみ可能" : "May only watch this Mac"))
        } else if !uses.isEmpty {
            let names = uses.map(\.machine.name)
            let control = uses.contains(where: \.control)
            parts.append(
                japanese
                    ? names.joined(separator: "、") + (control ? "を操作可能" : "を表示のみ可能")
                    : (control ? "May use " : "May only watch ") + names.joined(separator: ", "))
        }
        return parts.joined(separator: " · ")
    }

    /// `Connected`, or when it last was: `Yesterday`, `3 weeks ago`.
    public func presence(now: Date, japanese: Bool = false) -> String {
        if connected { return japanese ? "接続中" : "Connected" }
        if let lastSeen { return agoText(lastSeen, now: now, japanese: japanese) }
        // Of the user's own nobody has said yet when they were there.
        guard member == nil else { return japanese ? "未確認" : "Not seen yet" }
        return japanese ? "未接続" : "Never connected"
    }

    /// What ends when it is removed, in a sentence or two. `shows` as above.
    public func removal(shows: Bool, japanese: Bool = false) -> String {
        if staysWithOthers {
            return japanese
                ? "セッションはここに表示されなくなります。ほかのデバイスでは引き続き使えます。"
                : "Its sessions no longer show here. Your other devices keep it."
        }
        let names = uses.map(\.machine.name)
        let machines =
            japanese
            ? names.joined(separator: "、")
            : names.count < 3
                ? names.joined(separator: " and ")
                : names.dropLast().joined(separator: ", ") + " and " + names.last!
        let goesOn = japanese ? "実行中のセッションは続きます。" : " What runs on it goes on."
        return switch (machine != nil && shows, uses.isEmpty, japanese) {
        case (true, false, false):
            "Its sessions no longer show here, and it can no longer use \(machines)." + goesOn
        case (true, false, true):
            "セッションはここに表示されなくなり、\(machines)も使えなくなります。" + goesOn
        case (true, true, false): "Its sessions no longer show here." + goesOn
        case (true, true, true): "セッションはここに表示されなくなります。" + goesOn
        case (false, false, false): "It can no longer use \(machines)."
        case (false, false, true): "\(machines)を使えなくなります。"
        case (false, true, false): "This Mac forgets it."
        case (false, true, true): "このMacの登録から消えます。"
        }
    }
}

/// When something was: `Just now`, `Yesterday`, `3 weeks ago`.
public func agoText(_ date: Date, now: Date, japanese: Bool = false) -> String {
    if now.timeIntervalSince(date) < 60 { return japanese ? "たった今" : "Just now" }
    let relative = RelativeDateTimeFormatter()
    relative.locale = Locale(identifier: japanese ? "ja_JP" : "en_US_POSIX")
    relative.unitsStyle = .full
    relative.dateTimeStyle = .named
    let text = relative.localizedString(for: date, relativeTo: now)
    return japanese
        ? text.replacingOccurrences(of: " ", with: "")
        : text.prefix(1).uppercased() + text.dropFirst()
}

/// Why `name` cannot be a device's new name, or `nil` when it can. `taken`
/// holds the names of the other devices.
public func deviceNameProblem(_ name: String, taken: Set<String>, japanese: Bool = false)
    -> String?
{
    if name.isEmpty { return japanese ? "名前を入力してください" : "Give the device a name" }
    if name.hasPrefix("-") {
        return japanese
            ? "文字か数字で始まる名前にしてください" : "Begin the name with a letter or a digit"
    }
    if taken.contains(name) {
        return japanese
            ? "ほかの名前にしてください（「\(name)」は使われています）"
            : "Take another name: “\(name)” is in use"
    }
    return nil
}

/// That a silent machine is tried again, and since when it is away: the time
/// today, the weekday within six days, else the date. `since` is `nil` when it
/// never answered here.
public func reconnectingText(
    since: Date?, now: Date, calendar: Calendar = .current, japanese: Bool = false
) -> String {
    guard let since else { return japanese ? "再接続中…" : "Reconnecting…" }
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
    return japanese ? "再接続中 · \(at)から切断" : "Reconnecting · away since \(at)"
}
