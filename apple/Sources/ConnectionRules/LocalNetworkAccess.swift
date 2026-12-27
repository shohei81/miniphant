import Foundation
import Network

/// Whether the system lets the app onto the local network, on the way to a
/// machine that was not reached.
public enum LocalNetworkAccess: Equatable, Sendable {
    /// The system is not what is in the way.
    case free
    /// The system asks the user now, and lets nothing through before the
    /// answer.
    case asked
    /// The user said no, now or long ago.
    case denied

    /// What there is to say of it; `nil` when there is nothing.
    public func sentence(japanese: Bool) -> String? {
        #if os(macOS)
            let system = "macOS"
            let page = "System Settings › Privacy & Security › Local Network"
            let japanesePage = "「システム設定」›「プライバシーとセキュリティ」›「ローカルネットワーク」"
        #else
            let system = "iOS"
            let page = "Settings › Privacy & Security › Local Network"
            let japanesePage = "「設定」›「プライバシーとセキュリティ」›「ローカルネットワーク」"
        #endif
        return switch self {
        case .free: nil
        case .asked:
            japanese
                ? "\(system)が、Miniphantにローカルネットワークの利用を許可するか尋ねています。「許可」を選んでください。"
                : "\(system) asks whether Miniphant may use the local network. Choose Allow."
        case .denied:
            japanese
                ? "\(system)が、Miniphantにローカルネットワークの利用を許可していません。\(japanesePage)で許可してください。"
                : "\(system) keeps Miniphant from the local network. Allow it in \(page)."
        }
    }
}

/// The user's permission for the app to use the local network. The system is
/// asked for it only about what was not reached: the first time, it then asks
/// the user.
public struct LocalNetworkPermission: Sendable {
    /// An address of the local network itself, for what is no single machine:
    /// names such as `studio.local` and services are found there.
    public static let network = "224.0.0.251"

    /// What the system says about the way to `places`, addresses or names of
    /// one machine, each time that changes, up to `free`.
    public let access: @MainActor @Sendable (_ places: [String]) -> AsyncStream<LocalNetworkAccess>

    public init(
        access:
            @escaping @MainActor @Sendable (_ places: [String]) -> AsyncStream<LocalNetworkAccess>
    ) {
        self.access = access
    }

    /// What the system says now.
    @MainActor
    public func now(_ places: [String]) async -> LocalNetworkAccess {
        for await access in access(places) { return access }
        return .free
    }

    /// Does `work`, which reaches the machine at `places`. When the system
    /// keeps the app from there, `tell` hears so, and `work` that was
    /// `unreached` is done anew once the system lets it. The system is asked
    /// after a failure, or when there was none for `patience`: some work keeps
    /// trying by itself.
    @MainActor
    public func reach<Reached>(
        _ places: @escaping @MainActor () async -> [String], patience: Duration = .seconds(2),
        unreached: (any Error) -> Bool,
        tell: @escaping @MainActor (LocalNetworkAccess) -> Void,
        work: @MainActor () async throws -> Reached
    ) async throws -> Reached {
        while true {
            var wasKept = false
            /// Comes back once the system is not in the way.
            @MainActor func pass() async {
                for await access in access(await places()) where wasKept || access != .free {
                    // Given up, or reached meanwhile.
                    if Task.isCancelled { return }
                    wasKept = true
                    tell(access)
                }
            }
            let early = Task {
                guard (try? await Task.sleep(for: patience)) != nil else { return }
                await pass()
            }
            defer { early.cancel() }
            do {
                return try await work()
            } catch where unreached(error) {
                early.cancel()
                await pass()
                try Task.checkCancellation()
                if !wasKept { throw error }
            }
        }
    }
}

extension LocalNetworkPermission {
    /// The one the system has.
    public static let system = LocalNetworkPermission { places in
        AsyncStream { continuation in
            let look = Look(at: places) { access in
                continuation.yield(access)
                if access == .free { continuation.finish() }
            }
            continuation.onTermination = { _ in Task { @MainActor in look.end() } }
        }
    }
}

/// Follows what the system decides about a few places, without sending
/// anything to them: a UDP connection is ready as soon as there is a way.
///
/// One that is kept back looks the same before the user's answer and after a
/// no. Only a search for services tells them apart: it is refused after a no,
/// and finds nothing before.
@MainActor
private final class Look {
    /// How long a name may take to be found, after which nothing is said.
    private static let naming = Duration.seconds(5)
    /// How long the refusal of a search may take. It came within 20 ms on
    /// macOS 15, 26 and 27.
    private static let refusing = Duration.milliseconds(200)

    private let say: (LocalNetworkAccess) -> Void
    private var said: LocalNetworkAccess?
    /// The names and addresses nothing is known of yet.
    private var open: Set<String> = []
    /// Whether the system keeps the app from each address.
    private var kept: [String: Bool] = [:]
    private var ways: [NWConnection] = []
    private var search: NWBrowser?
    /// Whether the search was refused, once it is known.
    private var refused: Bool?
    private var limits: [Task<Void, Never>] = []
    private var ended = false

    init(at places: [String], say: @escaping (LocalNetworkAccess) -> Void) {
        self.say = say
        for place in places {
            if place.lowercased().hasSuffix(".local") {
                // Such a name is not found either while the app is kept back.
                follow(LocalNetworkPermission.network)
            } else if IPv4Address(place) != nil || IPv6Address(place) != nil {
                follow(place)
            } else {
                find(place)
            }
        }
        limit(Self.naming) { look in look.open = [] }
        weigh()
    }

    func end() {
        ended = true
        for limit in limits { limit.cancel() }
        for way in ways { way.cancel() }
        search?.cancel()
        ways = []
        search = nil
    }

    private func limit(_ time: Duration, _ reached: @escaping @MainActor (Look) -> Void) {
        limits.append(
            Task { [weak self] in
                guard (try? await Task.sleep(for: time)) != nil, let self else { return }
                reached(self)
                weigh()
            })
    }

    /// The addresses of a name. A connection to the name itself does not say
    /// that it is kept back.
    private func find(_ name: String) {
        open.insert(name)
        DispatchQueue.global(qos: .userInitiated).async { [weak self] in
            let addresses = numbers(of: name)
            DispatchQueue.main.async {
                guard let self, !self.ended else { return }
                self.open.remove(name)
                addresses.forEach(self.follow)
                self.weigh()
            }
        }
    }

    private func follow(_ address: String) {
        guard kept[address] == nil, open.insert(address).inserted else { return }
        // To the port that throws everything away.
        let way = NWConnection(host: NWEndpoint.Host(address), port: 9, using: .udp)
        way.stateUpdateHandler = { [weak self, weak way] state in
            let denied = way?.currentPath?.unsatisfiedReason == .localNetworkDenied
            MainActor.assumeIsolated { self?.changed(address, state, denied: denied) }
        }
        ways.append(way)
        // On the main queue, so the handler runs on the main actor.
        way.start(queue: .main)
    }

    private func changed(_ address: String, _ state: NWConnection.State, denied: Bool) {
        switch state {
        case .waiting: kept[address] = denied
        case .ready, .failed: kept[address] = false
        default: return
        }
        open.remove(address)
        weigh()
    }

    private func weigh() {
        let now: LocalNetworkAccess
        if kept.values.contains(true) {
            startSearch()
            guard let refused else { return }
            now = refused ? .denied : .asked
        } else if open.isEmpty {
            now = .free
        } else {
            return
        }
        guard !ended, said != now, said != .free else { return }
        said = now
        say(now)
    }

    private func startSearch() {
        guard search == nil, !ended else { return }
        let search = NWBrowser(for: .bonjour(type: "_miniphant._udp", domain: nil), using: .init())
        search.stateUpdateHandler = { [weak self] state in
            guard case .waiting(.dns(DNSServiceErrorType(kDNSServiceErr_PolicyDenied))) = state
            else { return }
            MainActor.assumeIsolated {
                self?.refused = true
                self?.weigh()
            }
        }
        self.search = search
        limit(Self.refusing) { look in look.refused = look.refused ?? false }
        search.start(queue: .main)
    }
}

/// The addresses of a name in figures. Waits for the DNS server, to which the
/// permission does not apply.
private func numbers(of name: String) -> [String] {
    var hints = addrinfo()
    hints.ai_socktype = SOCK_DGRAM
    var found: UnsafeMutablePointer<addrinfo>?
    guard getaddrinfo(name, nil, &hints, &found) == 0 else { return [] }
    defer { freeaddrinfo(found) }
    return sequence(first: found, next: { $0?.pointee.ai_next }).compactMap { info in
        guard let info = info?.pointee else { return nil }
        var text = [CChar](repeating: 0, count: Int(NI_MAXHOST))
        guard
            getnameinfo(
                info.ai_addr, info.ai_addrlen, &text, socklen_t(text.count), nil, 0, NI_NUMERICHOST)
                == 0
        else { return nil }
        return String(decoding: text.prefix { $0 != 0 }.map(UInt8.init(bitPattern:)), as: UTF8.self)
    }
}
