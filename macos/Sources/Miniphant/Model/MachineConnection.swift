import Foundation
import MphantFFI
import Observation

/// One paired machine: its hub connection and the sessions the hub reports.
@MainActor
@Observable
final class MachineConnection: Identifiable {
    enum State: Equatable {
        case connecting
        case connected
        /// The connection failed and the client core is retrying.
        case retrying(reason: String)
        /// The hub no longer accepts this device, or its pairing link is gone.
        case needsPairing(reason: String)
    }

    /// Sessions that changed their need for the user in one hub update.
    struct BlockedChange {
        var began: [Session] = []
        var ended: [String] = []
    }

    let id: UUID
    /// The name the user gave this machine; the hub's own name otherwise.
    var customName: String?
    private(set) var state: State
    private(set) var address: String?
    private(set) var hubName: String?
    /// False while the hub cannot reach herdr on its machine.
    private(set) var herdrOnline = true
    private(set) var sessions: [Session] = []

    /// Runs after every change to `state` or `sessions`.
    @ObservationIgnored var onChange: ((BlockedChange) -> Void)?
    @ObservationIgnored private var hub: Hub?
    /// Identifies the current hub so late events of a replaced one are dropped.
    @ObservationIgnored private var generation = 0
    /// Statuses in the last update with herdr online; `nil` until the first.
    @ObservationIgnored private var knownStatuses: [String: SessionStatus]?

    /// `link` is `nil` when the keychain no longer holds one for this machine.
    init(id: UUID, customName: String?, link: String?) {
        self.id = id
        self.customName = customName
        state = .needsPairing(reason: "The pairing link is missing from the Keychain.")
        if let link {
            do {
                try connect(link: link)
            } catch {
                state = .needsPairing(reason: error.userMessage)
            }
        }
    }

    var name: String {
        customName ?? hubName ?? address ?? "Machine"
    }

    /// True when the hub runs on this Mac, so its sessions can be attached to
    /// directly through the local herdr.
    var isLocal: Bool {
        address.map(HubAddress.isLoopback) ?? false
    }

    var needsPairing: Bool {
        if case .needsPairing = state { return true }
        return false
    }

    func session(id: String) -> Session? {
        sessions.first { $0.id == id }
    }

    /// Replaces the hub connection with one for `link`.
    func connect(link: String) throws {
        let address = try pairingLinkAddress(link: link)
        generation += 1
        let generation = generation
        let observer = HubEvents { [weak self] event in
            guard let self, self.generation == generation else { return }
            self.handle(event)
        }
        hub = try Hub.connect(link: link, observer: observer)
        self.address = address
        state = .connecting
        sessions = []
        herdrOnline = true
        knownStatuses = nil
    }

    /// Drops the connection; the client core stops when its hub is released.
    func disconnect() {
        generation += 1
        hub = nil
    }

    func prompt(_ text: String, session: String) async throws {
        try await liveHub().prompt(session: session, text: text)
    }

    func press(_ keys: [String], session: String) async throws {
        try await liveHub().keys(session: session, keys: keys)
    }

    func read(session: String, lines: UInt32) async throws -> String {
        try await liveHub().read(session: session, lines: lines)
    }

    private func liveHub() throws -> Hub {
        guard let hub else { throw HubError.Rejected }
        return hub
    }

    private func handle(_ event: HubEvents.Event) {
        var change = BlockedChange()
        switch event {
        case .status(.connecting):
            state = .connecting
        case .status(.connected):
            state = .connected
        case .status(.retrying(let reason)):
            state = .retrying(reason: reason)
        case .status(.stopped(let reason)):
            // Final: the client core has given up, so its sessions are gone.
            state = .needsPairing(reason: reason)
            hub = nil
            change.ended = sessions.filter { $0.state == .blocked }.map(\.id)
            sessions = []
        case .machine(let machine):
            change = apply(machine)
        }
        onChange?(change)
    }

    private func apply(_ machine: Machine) -> BlockedChange {
        // Assigning notifies observers even when nothing changed, and hubs
        // repeat snapshots; only real changes should redraw the sidebar.
        if hubName != machine.name { hubName = machine.name }
        if herdrOnline != machine.online { herdrOnline = machine.online }
        if sessions != machine.sessions { sessions = machine.sessions }
        // While herdr is down the hub reports no sessions. Keeping the last
        // statuses avoids announcing every blocked session again when it
        // comes back.
        guard machine.online else { return BlockedChange() }

        let statuses = Dictionary(
            machine.sessions.map { ($0.id, $0.state) }, uniquingKeysWith: { first, _ in first })
        defer { knownStatuses = statuses }
        // The first update is the baseline: what is already blocked shows in
        // the inbox without a notification.
        guard let knownStatuses else { return BlockedChange() }
        return BlockedChange(
            began: machine.sessions.filter {
                $0.state == .blocked && knownStatuses[$0.id] != .blocked
            },
            ended: knownStatuses.compactMap { id, status in
                status == .blocked && statuses[id] != .blocked ? id : nil
            })
    }
}

/// Receives hub callbacks on the client core's threads and replays them, in
/// order, on the main actor.
private final class HubEvents: HubObserver {
    enum Event: Sendable {
        case status(Status)
        case machine(Machine)
    }

    private let deliver: @MainActor @Sendable (Event) -> Void

    init(deliver: @escaping @MainActor @Sendable (Event) -> Void) {
        self.deliver = deliver
    }

    func statusChanged(status: Status) {
        post(.status(status))
    }

    func machineChanged(machine: Machine) {
        post(.machine(machine))
    }

    private func post(_ event: Event) {
        // The main queue is serial, which keeps events in the hub's order.
        DispatchQueue.main.async { [deliver] in
            MainActor.assumeIsolated { deliver(event) }
        }
    }
}

enum HubAddress {
    /// Whether a `host:port` hub address names this machine itself.
    static func isLoopback(_ address: String) -> Bool {
        var host = address
        if let colon = host.lastIndex(of: ":") {
            host = String(host[..<colon])
        }
        host = host.trimmingCharacters(in: CharacterSet(charactersIn: "[]"))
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
}
