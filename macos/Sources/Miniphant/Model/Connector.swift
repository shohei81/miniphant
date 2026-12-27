import AppKit
import ConnectionRules
import HubSession
import MphantFFI

/// Connects this Mac to other machines, and other devices to them, as the
/// desk asks: finds what can be added, and tells the desk how far it got.
@MainActor
final class Connector {
    /// What installs Miniphant on a machine, as the user would type it there.
    private static let install =
        "curl -fsSL https://shohei81.github.io/miniphant/install.sh | sh -s -- --no-app"

    private unowned let app: AppModel
    private let desk: Desk
    /// Carries out what the desk answered; without an answer, only draws anew.
    private let tell: (DeskResponse?) -> Void

    /// Looks for machines nearby, while the picker is open.
    private var nearby: Nearby?
    private var found: [DeskNearby] = []
    /// Hears whether macOS lets the app look at all.
    private var mayLook: Task<Void, Never>?
    /// What adds a machine now, by the number the desk gave it.
    private var adding: [UInt32: Task<Void, Never>] = [:]
    private var asking: [UInt32: Asking] = [:]
    /// The hosts that want something done in a terminal: what it is.
    private var commands: [String: String] = [:]
    /// What waits for a terminal to be done with.
    private var terminals: [SessionRef: Terminal] = [:]
    private var requests: [UUID: WantsIn] = [:]

    private struct Terminal {
        /// Its hub has listed it.
        var seen = false
        let ended: () -> Void
    }

    init(app: AppModel, desk: Desk, tell: @escaping (DeskResponse?) -> Void) {
        self.app = app
        self.desk = desk
        self.tell = tell
    }

    // MARK: - Letting a device in

    func invite(_ ask: UInt32, to machine: String, control: Bool) {
        guard let session = app.machine(id: machine) else { return }
        Task {
            do {
                let invited = try await session.invite(control: control)
                tell(
                    desk.invited(
                        ask: ask, machine: machine, ticket: invited.ticket, link: invited.link,
                        until: invited.until))
            } catch {
                desk.inviteFailed(ask: ask, problem: error.userMessage)
                tell(nil)
            }
        }
    }

    func closeInvite(_ ticket: UInt64, of machine: String) {
        app.machine(id: machine)?.closeInvite(ticket)
    }

    func added(_ device: DeviceAdded, to machine: HubSession) {
        let newcomer = app.circle.flatMap { circle in
            device.ticket.flatMap { machine.newcomer(with: $0, in: circle) }
        }
        Task {
            var known = false
            if newcomer == nil, device.ticket != nil {
                // The hub's list tells which device it is, by more than its name.
                await machine.refreshDevices()
                let listed = machine.devices?.first { $0.name == device.name }?.id
                known = listed != nil && app.ownDevices.contains { $0.infoId == listed }
            }
            tell(
                desk.deviceAdded(
                    machine: machine.id.uuidString, name: device.name, kind: device.kind,
                    ticket: device.ticket, newcomer: newcomer, known: known))
        }
    }

    /// The device that came with the code `ticket` is the user's.
    func letJoin(_ ticket: UInt64, of machine: String) {
        guard let circle = app.circle, let session = app.machine(id: machine) else { return }
        Task {
            var problem: String?
            do {
                try await session.joins(circle, with: ticket)
            } catch {
                problem = error.userMessage
            }
            desk.joined(machine: machine, ticket: ticket, problem: problem)
            tell(nil)
        }
    }

    func introduce(_ ticket: UInt64, of machine: String, control: Bool, to others: [String]) {
        guard let session = app.machine(id: machine) else { return }
        Task {
            var has: [HubSession] = []
            do {
                has = try await session.introduce(
                    ticket: ticket, control: control, to: others.compactMap(app.machine(id:)))
            } catch {
                desk.say(text: error.userMessage, error: true)
            }
            desk.introduced(
                machine: machine, ticket: ticket, machines: has.map(\.id.uuidString))
            tell(nil)
        }
    }

    // MARK: - Finding machines

    func findMachines() {
        if app.findsNearby, nearby == nil {
            look()
            mayLook?.cancel()
            mayLook = Task { [weak self, app] in
                for await access in app.localNetwork.access([LocalNetworkPermission.network]) {
                    guard let self, !Task.isCancelled else { return }
                    // What was asked meanwhile went nowhere.
                    if access == .free, app.nearbyAccess != .free { look() }
                    app.nearbyAccess = access
                }
            }
        }
        showFound()
        Task {
            let hosts = await Task.detached { sshHosts() }.value
            desk.setSshHosts(hosts: hosts)
            tell(nil)
        }
    }

    private func look() {
        // One that cannot look finds nothing.
        nearby = try? Nearby.look(listener: Found { [weak self] in self?.found($0) })
    }

    /// The picker is closed: nobody is asked for any more.
    func stopLooking() {
        mayLook?.cancel()
        mayLook = nil
        app.nearbyAccess = .free
        nearby = nil
        found = []
    }

    private func found(_ machines: [DeskNearby]) {
        guard nearby != nil else { return }
        found = machines
        showFound()
        tell(nil)
    }

    /// Without this Mac, and the machines the app has.
    private func showFound() {
        let known = Set(
            app.machines.compactMap(\.visibleAs) + app.machines.compactMap(\.machineId))
        desk.setNearby(nearby: found.filter { !known.contains($0.peer) })
    }

    // MARK: - Adding a machine

    /// Runs `work`, which ends with the machine and whether it was let in here
    /// too, and tells the desk how it went.
    private func add(
        _ ask: UInt32, named name: String?,
        _ work: @escaping @MainActor () async throws -> (machine: HubSession, both: Bool)?
    ) {
        adding[ask] = Task {
            defer { adding[ask] = nil }
            do {
                try app.checkKey()
                guard let (machine, both) = try await work(), !Task.isCancelled else { return }
                desk.machineAdded(
                    ask: ask, machineId: machine.machineId ?? "", name: machine.name, both: both)
                tell(nil)
            } catch {
                guard !Task.isCancelled else { return }
                failed(ask, connectProblem(error, name: name))
            }
        }
    }

    /// Does `work`, which reaches a machine for the request `ask`. While macOS
    /// keeps the app from there, the desk says so, and it goes on by itself.
    private func reach<Reached>(
        _ ask: UInt32, at places: @escaping @MainActor () async -> [String],
        _ work: @MainActor () async throws -> Reached
    ) async throws -> Reached {
        try await app.localNetwork.reach(places, unreached: isUnreached) { [self] access in
            let state: DeskConnectState =
                switch access {
                case .free: .connecting
                case .asked: .networkAsked
                case .denied: .networkDenied
                }
            tell(desk.connecting(ask: ask, state: state))
        } work: {
            try await work()
        }
    }

    private func failed(_ ask: UInt32, _ problem: String) {
        asking[ask] = nil
        tell(desk.connecting(ask: ask, state: .failed(problem: problem)))
    }

    func ask(_ ask: UInt32, peer: String) {
        guard let nearby else { return }
        let name = found.first { $0.peer == peer }?.name
        add(ask, named: name) { [self] in
            let places = nearby.addresses(peer: peer)
            let asking = try await reach(ask, at: { places }) {
                try await nearby.ask(
                    peer, device: app.device, name: HubInstall.thisMac, own: app.localConnection)
            }
            // Given up meanwhile.
            guard !Task.isCancelled else {
                asking.withdraw()
                return nil
            }
            self.asking[ask] = asking
            @MainActor func digits(allowed: Bool, both: Bool = false, own: Bool = false) {
                tell(
                    desk.connecting(
                        ask: ask,
                        state: .digits(
                            number: asking.number(), allowed: allowed, both: both, own: own,
                            confirmed: false)
                    ))
            }
            digits(allowed: false)
            let both = try await asking.answered()
            digits(allowed: true, both: both, own: await asking.isOwn())
            return nil
        }
    }

    /// Both users said that they see the same number, and this one `how` the
    /// two machines are to be connected.
    func accept(_ ask: UInt32, _ how: DeskAccept) {
        guard let asking = asking[ask] else { return }
        add(ask, named: nil) { [self] in
            // `cancel` finds it until it is done: nothing may be given once
            // the user said stop.
            defer { self.asking[ask] = nil }
            guard how != .own else {
                let enrolled = try await asking.acceptOwn()
                return (try app.connect(login: enrolled.login, called: enrolled.machine), false)
            }
            let letIn = try await asking.accept(both: how == .bothWays)
            let machine = try app.connect(
                login: letIn.enrolled.login, called: letIn.enrolled.machine)
            if let problem = letIn.problem { desk.say(text: problem, error: true) }
            return (machine, letIn.both)
        }
    }

    func cancel(_ ask: UInt32) {
        adding.removeValue(forKey: ask)?.cancel()
        asking.removeValue(forKey: ask)?.withdraw()
    }

    func paste(_ ask: UInt32, link: String?) {
        add(ask, named: nil) { [self] in
            let link = (link ?? NSPasteboard.general.string(forType: .string) ?? "")
                .trimmingCharacters(in: .whitespacesAndNewlines)
            // Says what it is before anything is asked for the way there.
            _ = try invitationMachineId(link: link)
            let enrolled = try await reach(ask, at: { linkAddresses(link: link) }) {
                try await app.device.enroll(
                    link: link, name: HubInstall.thisMac, kind: .computer)
            }
            return (try app.connect(login: enrolled.login, called: enrolled.machine), false)
        }
    }

    func addHost(_ ask: UInt32, _ host: String) {
        add(ask, named: host) { [self] in
            do {
                let machine = try await reach(
                    ask, at: { [app] in await app.places(ofHost: host) }
                ) {
                    try await join(host)
                }
                return (machine, false)
            } catch HostError.NeedsPerson(let command) {
                stop(ask, at: host, run: command, .needsTerminal(line: "ssh \(host)"))
            } catch HostError.NoHub(let install) {
                stop(ask, at: host, run: install, .notInstalled(line: Self.install))
            }
            return nil
        }
    }

    private func join(_ host: String) async throws -> HubSession {
        let joined = try await sshAdd(
            host: host, device: HubInstall.thisMac, listener: Unheard())
        // It was connected to already, so the certificate in the login is
        // proven, and may take the place of an entry.
        return try app.connect(login: joined.login, host: host, called: joined.machine)
    }

    /// The user has to say yes to `command`, of which `state` shows what
    /// matters: the rest of it only keeps the connection for later.
    private func stop(
        _ ask: UInt32, at host: String, run command: [String], _ state: DeskConnectState
    ) {
        commands[host] = shellLine(command: command)
        tell(desk.connecting(ask: ask, state: state))
    }

    /// Has the user do in a terminal what `ssh` cannot do alone, then goes on.
    func addInTerminal(_ ask: UInt32, window: UInt32, machine: String, host: String) {
        guard let line = commands.removeValue(forKey: host), let here = app.machine(id: machine)
        else { return }
        Task {
            do {
                let session = try await run(line, on: here) { [self] in
                    goOn(ask, with: host)
                }
                desk.opened(window: window, session: session.desk)
                tell(nil)
            } catch {
                desk.failed(window: window, problem: error.userMessage)
                failed(ask, error.userMessage)
            }
        }
    }

    /// The terminal is done with: what is still missing now is a failure, as
    /// nobody looks at the picker any more.
    private func goOn(_ ask: UInt32, with host: String) {
        add(ask, named: host) { [self] in (try await joinUnseen(host), false) }
    }

    /// Joins a host while no picker is open that would say what is in the way.
    private func joinUnseen(_ host: String) async throws -> HubSession {
        try await app.localNetwork.reach(
            { [app] in await app.places(ofHost: host) }, unreached: isUnreached
        ) { [self] access in
            guard let text = access.sentence(japanese: L10n.now == .ja) else { return }
            desk.say(text: text, error: access == .denied)
            tell(nil)
        } work: {
            try await join(host)
        }
    }

    /// Joining a host once more starts its hub.
    func start(_ machine: HubSession) {
        guard let host = app.host(of: machine) else { return }
        Task {
            do {
                _ = try await joinUnseen(host)
            } catch {
                desk.say(text: connectProblem(error, name: host), error: true)
                tell(nil)
            }
        }
    }

    /// A machine that is there already wants a password again.
    func signIn(to machine: HubSession, with command: [String]) {
        guard let here = app.localConnection, here.state == .connected else {
            let host = app.host(of: machine) ?? machine.name
            return desk.say(
                text: L10n.now.t(
                    "Run ssh \(host) in a terminal once, then try again. With agents running on this computer, Miniphant opens that terminal itself.",
                    "ターミナルで一度 ssh \(host) を実行してから、もう一度試してください。このパソコンでエージェントを動かしていれば、そのターミナルはMiniphantが開きます。"
                ), error: true)
        }
        Task {
            do {
                let session = try await run(shellLine(command: command), on: here) {
                    machine.reconnect()
                }
                tell(desk.open(session: session.desk))
            } catch {
                desk.say(text: error.userMessage, error: true)
                tell(nil)
            }
        }
    }

    /// Runs a line in a shell of its own, which ends with it when it went
    /// well, and stays to be read when it did not.
    private func run(
        _ line: String, on machine: HubSession, ended: @escaping () -> Void
    ) async throws -> SessionRef {
        let home = FileManager.default.homeDirectoryForCurrentUser.path
        let opened = try await machine.newSession(
            in: home, harness: nil, text: "\(line) && exit", vim: false)
        let session = SessionRef(machine: machine.id, session: opened.session)
        terminals[session] = Terminal(ended: ended)
        machinesChanged()
        return session
    }

    // MARK: - What the machines say

    /// Whether that changed what is on show.
    @discardableResult
    func machinesChanged() -> Bool {
        for (session, terminal) in terminals {
            guard let machine = app.machine(id: session.machine), machine.state == .connected,
                machine.knowsSessions
            else { continue }
            if machine.session(id: session.session) != nil {
                terminals[session]?.seen = true
            } else if terminal.seen {
                terminals[session] = nil
                terminal.ended()
            }
        }
        var changed = false
        for machine in app.machines where requests[machine.id] != machine.wantsIn {
            requests[machine.id] = machine.wantsIn
            desk.setJoinRequest(machine: machine.id.uuidString, request: machine.wantsIn)
            changed = true
        }
        return changed
    }

    func answer(_ id: UInt64, on machine: String, _ answer: DeskJoinAnswer) {
        guard let machine = app.machine(id: machine) else { return }
        Task {
            do {
                switch answer {
                case .refuse: try await machine.answer(ask: id, .refuse)
                case .allow: try await machine.answer(ask: id, .allow)
                case .allowBoth: try await machine.answer(ask: id, .allowBoth)
                case .own:
                    try app.checkKey()
                    guard let circle = app.circle else { return }
                    try await machine.letIn(ask: id, to: circle)
                }
            } catch {
                desk.say(text: error.userMessage, error: true)
                tell(nil)
            }
        }
    }
}

/// Hears of the machines nearby on the client core's threads.
private final class Found: NearbyListener {
    private let deliver: @MainActor @Sendable ([DeskNearby]) -> Void

    init(_ deliver: @escaping @MainActor @Sendable ([DeskNearby]) -> Void) {
        self.deliver = deliver
    }

    func changed(machines: [DeskNearby]) {
        DispatchQueue.main.async { [deliver] in
            MainActor.assumeIsolated { deliver(machines) }
        }
    }
}

/// Joining a host takes a moment; the row that connects says so already.
private final class Unheard: SshJoinListener {
    func step(step: SshStep) {}
}
