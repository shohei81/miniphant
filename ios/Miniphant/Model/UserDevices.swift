import Foundation
import MphantFFI
import Observation

/// What came about without the user, or waits for their word. A `machine` is
/// known by its hub's id, and `name` is what it was called then.
enum News: Codable, Hashable {
    /// Another of the user's devices shares the machine, and this phone has it
    /// now.
    case added(machine: String, name: String, by: String?)
    /// This phone is none of the user's devices any more.
    case removed(by: String?)
    /// The machine alone lets this phone in no more. `told` once the user put
    /// its card away: the machine's page goes on saying it.
    case shutOut(machine: String, name: String, by: String?, told: Bool)
    /// The user added the machine here and has not said yet whether their
    /// other devices get it.
    case unasked(machine: String)

    var machine: String? {
        switch self {
        case .added(let machine, _, _), .shutOut(let machine, _, _, _), .unasked(let machine):
            machine
        case .removed: nil
        }
    }

    fileprivate var isAdded: Bool { if case .added = self { true } else { false } }
}

/// The phone's machines, as `UserDevices` deals with them: by their hubs' ids.
@MainActor
protocol KnownMachines: AnyObject {
    /// Those it connects to.
    var connecting: [String] { get }
    /// What the phone calls the machine; `nil` for one it does not have.
    func name(of machine: String) -> String?
    /// Connects with the machine, in place of the login there was for it.
    func keep(_ enrolled: Enrolled) throws
    func drop(_ machines: [String])
}

/// The user's devices and machines as this phone knows them, which the client
/// core keeps in step with the others, and what the user is to hear of it.
@MainActor
@Observable
final class UserDevices {
    /// This phone first; empty until it joined others.
    private(set) var all: [CircleDevice] = []
    /// The machines all of them have.
    private(set) var shared: [CircleMachine] = []
    /// Those of this phone that the others could get.
    private(set) var sharing: [String: Sharing] = [:]
    /// Kept until the user has seen or answered it: the app may end before.
    private(set) var news: [News] {
        didSet {
            guard news != oldValue else { return }
            defaults.set(try? JSONEncoder().encode(news), forKey: Self.newsKey)
        }
    }
    /// Whether to join the devices of another, the first to ask first. Not
    /// kept: a question the app ended with was answered with no.
    private(set) var joining: [Joining] = [] {
        didSet { if joining != oldValue { onJoining?() } }
    }

    @ObservationIgnored weak var machines: (any KnownMachines)?
    /// Runs when `joining` changed.
    @ObservationIgnored var onJoining: (() -> Void)?
    @ObservationIgnored private let circle: any CircleProtocol
    @ObservationIgnored private let defaults: UserDefaults

    private static let newsKey = "news"

    /// `keep` gets what `open` is to be given at the next start: it holds a
    /// key.
    init(
        defaults: UserDefaults, keep: @escaping @Sendable (String) -> Void,
        open: (any CircleSink) -> any CircleProtocol
    ) {
        self.defaults = defaults
        news =
            defaults.data(forKey: Self.newsKey)
            .flatMap { try? JSONDecoder().decode([News].self, from: $0) } ?? []
        let events = CircleEvents(keep: keep)
        circle = open(events)
        events.devices = self
        refresh()
    }

    // MARK: - What there is

    var others: [CircleDevice] { all.filter { !$0.this } }

    /// Whether every device of the user has the machine.
    func isShared(_ machine: String) -> Bool {
        !others.isEmpty && shared.contains { $0.machineId == machine }
    }

    /// That the machine lets this phone in no more, and who removed it.
    func shutOut(at machine: String) -> News? {
        news.first { if case .shutOut(machine, _, _, _) = $0 { true } else { false } }
    }

    /// The machine to ask about whether the others get it.
    var unasked: (machine: String, sharing: Sharing)? {
        for case .unasked(let machine) in news {
            if let sharing = sharing[machine] { return (machine, sharing) }
        }
        return nil
    }

    /// The machines that came by themselves.
    var added: [News] { news.filter(\.isAdded) }

    /// What the user is to be told, a card each; what one device added is on
    /// one.
    var untold: [[News]] {
        var cards: [[News]] = []
        for one in news {
            switch one {
            case .unasked, .shutOut(_, _, _, told: true): continue
            case .added(_, _, let by):
                let card = cards.firstIndex {
                    if case .added(_, _, by) = $0[0] { true } else { false }
                }
                if let card { cards[card].append(one) } else { cards.append([one]) }
            case .removed, .shutOut: cards.append([one])
            }
        }
        return cards
    }

    fileprivate func refresh() {
        all = circle.devices()
        shared = circle.machines()
        sharing = (machines?.connecting ?? []).reduce(into: [:]) {
            $0[$1] = circle.sharing(machineId: $1)
        }
        news.removeAll { one in
            if case .unasked(let machine) = one { isShared(machine) } else { false }
        }
    }

    // MARK: - What the phone and its user do

    /// For each machine the phone connects to.
    func attach(_ hub: Hub) { circle.attach(hub: hub) }

    /// The user added the machine on this phone.
    func userAdded(_ machine: String) {
        news = without([machine]) + [.unasked(machine: machine)]
        refresh()
    }

    /// The user wants the machine given to the others.
    func askToShare(_ machine: String) {
        news = [.unasked(machine: machine)] + news.filter { $0 != .unasked(machine: machine) }
    }

    /// The machine lets this phone in.
    func letIn(_ machine: String) {
        guard let shutOut = shutOut(at: machine) else { return }
        news.removeAll { $0 == shutOut }
    }

    /// The user took the machine off this phone alone: it does not come back by
    /// itself.
    func forget(_ machine: String) {
        circle.forgetMachine(machineId: machine)
        dropped([machine])
    }

    /// The user has read these.
    func told(_ read: [News]) {
        news = news.compactMap { one in
            guard read.contains(one) else { return one }
            guard case .shutOut(let machine, let name, let by, _) = one,
                machines?.name(of: machine) != nil
            else { return nil }
            return .shutOut(machine: machine, name: name, by: by, told: true)
        }
    }

    /// Gives the machine to the user's other devices, now and later.
    func share(_ machine: String) async throws {
        try await circle.share(machineId: machine)
        answered(machine)
    }

    func keepHere(_ machine: String) {
        circle.keepHere(machineId: machine)
        answered(machine)
    }

    private func answered(_ machine: String) {
        news.removeAll { $0 == .unasked(machine: machine) }
    }

    func join(_ asked: Joining) {
        joining.removeAll { $0 == asked }
        circle.join(number: asked.number)
    }

    func decline(_ asked: Joining) {
        joining.removeAll { $0 == asked }
        circle.decline(number: asked.number)
    }

    /// The devices that go with this one unless the user keeps them, the
    /// newest first.
    func goesWith(_ device: CircleDevice) -> [CircleDevice] {
        circle.goesWith(deviceId: device.id)
    }

    /// Removes the device from every machine, with those that go with it but
    /// for `keep`.
    func remove(_ device: CircleDevice, keep: [CircleDevice], itsMachine: Bool) throws {
        try circle.removeDevice(deviceId: device.id, keep: keep.map(\.id), itsMachine: itsMachine)
    }

    /// Takes the machine from all of the user's devices, this one too.
    func removeMachine(_ machine: String) { circle.removeMachine(machineId: machine) }

    /// Comes back once the machines that answer have heard it.
    func leave() async { await circle.leave() }

    // MARK: - What the others do

    fileprivate func came(_ enrolled: Enrolled, by: String?) {
        guard let machines else { return }
        let machine = enrolled.machineId
        let isNew = machines.name(of: machine) == nil
        // One whose login could not be kept comes again at the next start.
        guard (try? machines.keep(enrolled)) != nil else { return }
        news = without([machine])
        if isNew {
            let name = machines.name(of: machine) ?? enrolled.machine
            news.append(.added(machine: machine, name: name, by: by))
        }
        refresh()
    }

    fileprivate func gone(_ gone: [String]) {
        machines?.drop(gone)
        dropped(gone)
    }

    fileprivate func removed(by: String?) {
        news =
            news.filter {
                switch $0 {
                case .removed, .unasked: false
                case .added, .shutOut: true
                }
            } + [.removed(by: by)]
    }

    fileprivate func shutOut(_ machine: String, by: String?) {
        let name =
            machines?.name(of: machine)
            ?? circle.machines().first { $0.machineId == machine }?.name
        guard let name else { return }
        news = without([machine]) + [.shutOut(machine: machine, name: name, by: by, told: false)]
    }

    fileprivate func asks(_ asked: Joining) { joining.append(asked) }

    /// Nothing is said or asked any more about machines that are not here.
    private func dropped(_ machines: [String]) {
        news = without(machines)
        joining.removeAll { machines.contains($0.machineId) }
        refresh()
    }

    private func without(_ machines: [String]) -> [News] {
        news.filter { one in !machines.contains { $0 == one.machine } }
    }
}

/// Receives the client core's calls on its threads and replays them, in order,
/// on the main actor.
private final class CircleEvents: CircleSink {
    @MainActor weak var devices: UserDevices?
    private let keep: @Sendable (String) -> Void

    init(keep: @escaping @Sendable (String) -> Void) { self.keep = keep }

    /// At once: the core tells the others only what is kept here.
    func save(state: String) { keep(state) }

    func changed() { post { $0.refresh() } }
    func came(machine: Enrolled, by: String?) { post { $0.came(machine, by: by) } }
    func gone(machineIds: [String]) { post { $0.gone(machineIds) } }
    func removed(by: String?) { post { $0.removed(by: by) } }
    func shutOut(machineId: String, by: String?) { post { $0.shutOut(machineId, by: by) } }
    func asksToJoin(join: Joining) { post { $0.asks(join) } }

    private func post(_ event: @escaping @MainActor @Sendable (UserDevices) -> Void) {
        DispatchQueue.main.async {
            MainActor.assumeIsolated { if let devices = self.devices { event(devices) } }
        }
    }
}

// MARK: - In words

/// `iPhone, iPad and mini`.
func listed(_ names: [String]) -> String {
    guard let last = names.last, names.count > 1 else { return names.first ?? "" }
    return names.dropLast().joined(
        separator: String(localized: "list.separator", defaultValue: ", "))
        + String(localized: "list.and", defaultValue: " and ") + last
}

extension Joining {
    var title: String { String(localized: "Join your devices with those of \(from)?") }

    /// Who opens which sessions once both are joined, with everybody's name.
    var meaning: String {
        let theirs = devices + [from]
        let who = listed(theirs)
        let gives = listed(ourMachines)
        let gets = listed(machines)
        let isOne = theirs.count == 1
        let both =
            if gives.isEmpty {
                String(localized: "You then open the sessions of \(gets).")
            } else if gets.isEmpty {
                isOne
                    ? String(localized: "\(who) then opens the sessions of \(gives).")
                    : String(localized: "\(who) then open the sessions of \(gives).")
            } else {
                isOne
                    ? String(
                        localized:
                            "\(who) then opens the sessions of \(gives), and you those of \(gets).")
                    : String(
                        localized:
                            "\(who) then open the sessions of \(gives), and you those of \(gets).")
            }
        guard !ourDevices.isEmpty else { return both }
        return String(localized: "\(both) Your other devices do the same: \(listed(ourDevices)).")
    }
}

extension News {
    /// What one card says; several are what one device added.
    static func text(of card: [News]) -> String {
        switch card[0] {
        case .added(_, _, let by):
            let names = listed(
                card.compactMap { if case .added(_, let name, _) = $0 { name } else { nil } })
            return switch (by, card.count) {
            case (let by?, 1): String(localized: "\(names) was added by \(by)")
            case (let by?, _): String(localized: "\(names) were added by \(by)")
            case (nil, 1): String(localized: "\(names) was added by another of your devices")
            case (nil, _): String(localized: "\(names) were added by another of your devices")
            }
        case .removed(let by?): return String(localized: "This phone was removed by \(by).")
        case .removed(nil): return String(localized: "This phone was removed from your devices.")
        case .shutOut(_, let name, let by?, _):
            return String(
                localized:
                    "\(name) no longer lets this phone in: \(by) removed it there. On \(name), run mphd distrust, then add it again."
            )
        case .shutOut(_, let name, nil, _):
            return String(
                localized:
                    "\(name) no longer lets this phone in: it was removed there. On \(name), run mphd distrust, then add it again."
            )
        // Asked, not told.
        case .unasked: return ""
        }
    }
}
