import AppKit
import MphantFFI
import Observation

/// The app's state: paired machines, what the sidebar shows, and the selection.
@MainActor
@Observable
final class AppModel {
    /// The pairing sheet: a new machine, or a new link for an existing one.
    enum PairingRequest: Identifiable {
        case add
        case repair(MachineConnection)

        var id: UUID? {
            if case .repair(let machine) = self { return machine.id }
            return nil
        }
    }

    struct WorkspaceGroup: Identifiable {
        let name: String
        var sessions: [Session]
        var id: String { name }
    }

    struct WaitingSession: Identifiable {
        let machine: MachineConnection
        let session: Session
        var ref: SessionRef { SessionRef(machine: machine.id, session: session.id) }
        var id: SessionRef { ref }
    }

    private(set) var machines: [MachineConnection] = []
    var tab: SidebarTab {
        didSet { defaults.set(tab.rawValue, forKey: DefaultsKey.tab) }
    }
    var selection: SidebarSelection? {
        didSet { saveSelection() }
    }
    var searchText = ""
    var pairing: PairingRequest?
    /// The machine whose rename alert or removal confirmation is showing.
    var renaming: MachineConnection?
    var removing: MachineConnection?
    var creatingBot = false
    /// The bot whose removal is waiting for confirmation.
    var removingBot: BotRef?
    /// What a hub answered to an action that has no form to show it in.
    var failure: String?
    /// Bots the hub is starting right now; a start takes several seconds.
    private(set) var startingBots: Set<BotRef> = []
    /// False while the main window is closed.
    var windowOpen = true
    /// Bumped by menu commands; the views that own the fields move focus.
    private(set) var promptFocusRequests = 0
    private(set) var searchFocusRequests = 0

    @ObservationIgnored private let notifier = UserNotifier()
    @ObservationIgnored private let defaults = UserDefaults.standard
    @ObservationIgnored private var reconnectTriggers: ReconnectTriggers?

    init() {
        tab = defaults.string(forKey: DefaultsKey.tab).flatMap(SidebarTab.init) ?? .sessions
        machines = loadRecords().map { record in
            MachineConnection(
                id: record.id, customName: record.name, link: PairingStore.link(for: record.id))
        }
        machines.forEach(observe)
        selection = loadSelection()
        notifier.onOpen = { [weak self] target in self?.open(target) }
        notifier.isInFront = { [weak self] target in
            guard case .session(let ref) = target else { return false }
            return self?.selection == .session(ref) && NSApp.keyWindow != nil
        }
        if !machines.isEmpty { notifier.requestAuthorization() }
        reconnectTriggers = ReconnectTriggers { [weak self] in
            self?.machines.forEach { $0.reconnect() }
        }
        updateBadge()
    }

    // MARK: - Machines

    func machine(id: UUID) -> MachineConnection? {
        machines.first { $0.id == id }
    }

    /// The machine of the selected session or bot, which the Machine menu
    /// acts on.
    var selectedMachine: MachineConnection? {
        switch selection {
        case .session(let ref): machine(id: ref.machine)
        case .bot(let ref): machine(id: ref.machine)
        case .inbox, nil: nil
        }
    }

    /// Pairs a new machine. The link goes to the keychain before anything
    /// connects, so a machine never exists without its stored credential.
    func addMachine(link: String, name: String?) throws {
        let id = UUID()
        _ = try pairingLinkAddress(link: link)
        try PairingStore.save(link, for: id)
        let machine = MachineConnection(id: id, customName: name, link: link)
        observe(machine)
        machines.append(machine)
        saveRecords()
        notifier.requestAuthorization()
    }

    /// Gives an existing machine a new pairing link, e.g. after a revoke.
    func repair(_ machine: MachineConnection, link: String) throws {
        _ = try pairingLinkAddress(link: link)
        try PairingStore.save(link, for: machine.id)
        try machine.connect(link: link)
    }

    func rename(_ machine: MachineConnection, to name: String) {
        let name = name.trimmingCharacters(in: .whitespacesAndNewlines)
        machine.customName = name.isEmpty ? nil : name
        saveRecords()
    }

    func remove(_ machine: MachineConnection) {
        notifier.withdraw(ids: machine.sessions.map { blockedID(machine, session: $0.id) })
        machine.disconnect()
        PairingStore.remove(for: machine.id)
        machines.removeAll { $0.id == machine.id }
        saveRecords()
        if selectedMachine == nil, selection != .inbox {
            selection = nil
        }
        updateBadge()
    }

    private func observe(_ machine: MachineConnection) {
        machine.onChange = { [weak self, weak machine] change in
            guard let self, let machine else { return }
            self.announce(change, on: machine)
            self.updateBadge()
        }
        machine.onNotice = { [weak self, weak machine] notice in
            guard let self, let machine else { return }
            self.announce(notice, from: machine)
        }
    }

    // MARK: - Sessions

    /// The machine's sessions matching the search, grouped by workspace in
    /// the hub's order.
    func workspaces(of machine: MachineConnection) -> [WorkspaceGroup] {
        var groups: [WorkspaceGroup] = []
        for session in machine.sessions where matchesSearch(session, on: machine) {
            if let index = groups.firstIndex(where: { $0.name == session.workspace }) {
                groups[index].sessions.append(session)
            } else {
                groups.append(WorkspaceGroup(name: session.workspace, sessions: [session]))
            }
        }
        return groups
    }

    /// Sessions waiting for the user, across all machines.
    var waiting: [WaitingSession] {
        machines.flatMap { machine in
            machine.sessions
                .filter { $0.state == .blocked }
                .map { WaitingSession(machine: machine, session: $0) }
        }
    }

    var isSearching: Bool {
        !searchText.trimmingCharacters(in: .whitespaces).isEmpty
    }

    func showInbox() {
        tab = .sessions
        selection = .inbox
    }

    /// Moves the selection through the sessions in sidebar order.
    func selectSession(offset: Int) {
        let refs = machines.flatMap { machine in
            workspaces(of: machine).flatMap(\.sessions).map {
                SessionRef(machine: machine.id, session: $0.id)
            }
        }
        guard !refs.isEmpty else { return }
        let current: Int? =
            if case .session(let ref) = selection { refs.firstIndex(of: ref) } else { nil }
        let next =
            if let current {
                min(max(current + offset, 0), refs.count - 1)
            } else {
                offset > 0 ? 0 : refs.count - 1
            }
        tab = .sessions
        selection = .session(refs[next])
    }

    func focusPrompt() {
        promptFocusRequests += 1
    }

    func focusSearch() {
        tab = .sessions
        searchFocusRequests += 1
    }

    private func matchesSearch(_ session: Session, on machine: MachineConnection) -> Bool {
        let query = searchText.trimmingCharacters(in: .whitespaces)
        guard !query.isEmpty else { return true }
        return [
            session.agent, session.displayTitle, session.workspace, session.cwd ?? "",
            machine.botTitle(for: session) ?? "", machine.name,
        ]
        .contains { $0.localizedCaseInsensitiveContains(query) }
    }

    // MARK: - Bots

    /// Machines a bot can be created on: connected, with control access.
    var machinesForNewBot: [MachineConnection] {
        machines.filter { $0.state == .connected && $0.control }
    }

    func startBot(_ ref: BotRef) {
        guard let machine = machine(id: ref.machine), !startingBots.contains(ref) else { return }
        startingBots.insert(ref)
        Task {
            await report { try await machine.startBot(ref.bot) }
            startingBots.remove(ref)
        }
    }

    func removeBot(_ ref: BotRef) {
        guard let machine = machine(id: ref.machine) else { return }
        Task {
            let removed = await report { try await machine.removeBot(ref.bot) }
            if removed, selection == .bot(ref) { selection = nil }
        }
    }

    func removeRoutine(_ name: String, from ref: BotRef) {
        guard let machine = machine(id: ref.machine) else { return }
        Task {
            await report { try await machine.removeRoutine(name, bot: ref.bot) }
        }
    }

    /// Runs a hub command; a refusal or failure is shown as the hub worded
    /// it. Returns whether the command went through.
    @discardableResult
    private func report(_ command: () async throws -> Void) async -> Bool {
        do {
            try await command()
            return true
        } catch {
            failure = error.userMessage
            return false
        }
    }

    // MARK: - Notifications

    private func announce(_ change: MachineConnection.BlockedChange, on machine: MachineConnection)
    {
        notifier.withdraw(ids: change.ended.map { blockedID(machine, session: $0) })
        for session in change.began {
            notifier.post(
                id: blockedID(machine, session: session.id),
                title: "\(machine.botTitle(for: session) ?? session.agent) is waiting for you",
                subtitle: "\(machine.name) · \(session.workspace)",
                body: session.displayTitle,
                target: .session(SessionRef(machine: machine.id, session: session.id)))
        }
    }

    /// Something a bot or another device wants the user to see now.
    private func announce(_ notice: Notice, from machine: MachineConnection) {
        notifier.post(
            // Notices never replace one another.
            id: "notice/\(UUID().uuidString)",
            title: notice.title,
            subtitle: notice.bot.map { machine.bot(named: $0)?.title ?? $0 } ?? machine.name,
            body: notice.body,
            target: notice.bot.map { .bot(BotRef(machine: machine.id, bot: $0)) })
    }

    /// One notification per waiting session: a repeat replaces the earlier one.
    private func blockedID(_ machine: MachineConnection, session: String) -> String {
        "blocked/\(machine.id.uuidString)/\(session)"
    }

    private func open(_ target: UserNotifier.Target?) {
        switch target {
        case .session(let ref):
            tab = .sessions
            selection = .session(ref)
        case .bot(let ref):
            // A bot's notice leads to its session when it has one.
            if let machine = machine(id: ref.machine), let bot = machine.bot(named: ref.bot),
                let session = machine.session(of: bot)
            {
                tab = .sessions
                selection = .session(SessionRef(machine: machine.id, session: session.id))
            } else {
                tab = .bots
                selection = .bot(ref)
            }
        case nil:
            break
        }
        NSApp.activate()
        MiniphantApp.showWindow()
    }

    private func updateBadge() {
        let count = waiting.count
        NSApplication.shared.dockTile.badgeLabel = count > 0 ? String(count) : nil
    }

    // MARK: - Persistence

    /// What is remembered about a machine outside the keychain. The pairing
    /// link itself is never written here.
    private struct MachineRecord: Codable {
        let id: UUID
        var name: String?
    }

    private enum DefaultsKey {
        static let machines = "machines"
        static let selection = "selection"
        static let tab = "tab"
    }

    private func loadRecords() -> [MachineRecord] {
        guard let data = defaults.data(forKey: DefaultsKey.machines) else { return [] }
        return (try? JSONDecoder().decode([MachineRecord].self, from: data)) ?? []
    }

    private func saveRecords() {
        let records = machines.map { MachineRecord(id: $0.id, name: $0.customName) }
        defaults.set(try? JSONEncoder().encode(records), forKey: DefaultsKey.machines)
    }

    private func loadSelection() -> SidebarSelection? {
        guard let data = defaults.data(forKey: DefaultsKey.selection) else { return nil }
        return try? JSONDecoder().decode(SidebarSelection.self, from: data)
    }

    private func saveSelection() {
        defaults.set(try? JSONEncoder().encode(selection), forKey: DefaultsKey.selection)
    }
}
