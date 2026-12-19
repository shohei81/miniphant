import AppKit
import BotRules
import DeviceRules
import HubSession
import MphantFFI
import NotificationRules
import Observation
import SessionRules
import UniformTypeIdentifiers

/// The app's state: paired machines, what the sidebar shows, and the selection.
@MainActor
@Observable
final class AppModel {
    /// The pairing sheet: a new machine, or a new link for an existing one.
    enum PairingRequest: Identifiable {
        case add
        case repair(HubSession)

        var id: UUID? {
            if case .repair(let machine) = self { return machine.id }
            return nil
        }
    }

    struct WaitingSession: Identifiable {
        let machine: HubSession
        let session: Session
        var ref: SessionRef { SessionRef(machine: machine.id, session: session.id) }
        var id: SessionRef { ref }
    }

    struct PendingApproval: Identifiable {
        let machine: HubSession
        let approval: Approval
        var ref: ApprovalRef { ApprovalRef(machine: machine.id, id: approval.id) }
        var id: ApprovalRef { ref }
        /// Who asks: the bot's title, or a device paired with the hub.
        @MainActor var asker: String {
            approval.bot.map { machine.bot(named: $0)?.title ?? $0 } ?? "A device"
        }
    }

    /// The bot sheet: a new bot, or changes to an existing one.
    enum BotSheetRequest: Identifiable {
        /// A new bot, from the roles, or blank.
        case create
        /// A new bot named in the first run on a machine, `like` what the
        /// user said it should be like; its role comes next.
        case named(machine: UUID, title: String, like: String)
        case edit(BotRef)

        var id: String {
            switch self {
            case .create: "create"
            case .named(let machine, let title, _): "named/\(machine)/\(title)"
            case .edit(let ref): "edit/\(ref.machine)/\(ref.bot)"
            }
        }
    }

    private(set) var machines: [HubSession] = []
    /// The pages of the settings: what is the app's, not one bot's.
    enum SettingsPage: String, CaseIterable, Identifiable {
        case general, notifications, voice, devices

        func title(in lang: AppLanguage.ResolvedLanguage) -> String { lang.localized(title) }

        var id: String { rawValue }
        var title: String {
            switch self {
            case .general: "General"
            case .notifications: "Notifications"
            case .voice: "Voice"
            case .devices: "Devices"
            }
        }
    }

    var language: AppLanguage {
        didSet { language.save() }
    }

    var showingInbox = false {
        didSet { paneChanged() }
    }

    func openInbox() {
        settings = nil
        showingInbox = true
    }

    func closeInbox() { showingInbox = false }

    func toggleInbox() {
        if showingInbox { closeInbox() } else { openInbox() }
    }

    var tab: SidebarTab {
        didSet {
            defaults.set(tab.rawValue, forKey: DefaultsKey.tab)
            paneChanged()
        }
    }
    /// The session the focused pane of the Sessions tab shows.
    var session: SessionRef? {
        get { panes.session }
        set {
            if newValue != nil {
                showingInbox = false
                newSession = false
            }
            panes.session = newValue
            savePanes()
            paneChanged()
        }
    }
    /// How the Sessions tab is split into panes, kept across restarts.
    private(set) var panes = PaneLayout()
    /// The size the panes are laid out in, which keys move their lines in.
    @ObservationIgnored var paneArea = CGSize.zero
    /// The latest pane a menu command or a key sent the keyboard to.
    private(set) var paneKeyboardRequest = PaneKeyboardRequest()

    struct PaneKeyboardRequest: Equatable {
        var pane: UUID?
        /// Bumped with every request, so the same pane twice is two requests.
        var count = 0
    }
    /// The bot the Bots tab shows.
    var bot: BotRef? {
        didSet {
            if bot != nil { showingInbox = false }
            save(bot, as: DefaultsKey.bot)
            if botPage != bot { botPage = nil }
            if botBrowser != bot { botBrowser = nil }
            paneChanged()
        }
    }
    /// The bot whose page is on show instead of its conversation.
    var botPage: BotRef? {
        didSet {
            if botPage != nil { botBrowser = nil }
            frontChanged()
        }
    }
    /// The bot whose browser is on show instead of its conversation.
    var botBrowser: BotRef? {
        didSet {
            if botBrowser != nil { botPage = nil }
            frontChanged()
        }
    }
    /// What the pane beside the sidebar shows: the chosen tab's selection.
    var selection: SidebarSelection? {
        if showingInbox { return .inbox }
        return switch tab {
        case .sessions: session.map(SidebarSelection.session)
        case .bots: bot.map(SidebarSelection.bot)
        }
    }
    /// The entry of the inbox its list points at.
    var inboxFocus: InboxItem?
    var sidebarHidden = false
    var searchText = ""
    /// True while the search field of the Sessions tab is shown.
    var searching = false
    /// The theme the app wears.
    var themeChoice: ThemeChoice {
        didSet { themeChoice.apply() }
    }
    /// Whether the sidebar shows how much of each engine's usage windows
    /// is left.
    var showsUsage: Bool {
        didSet { defaults.set(showsUsage, forKey: DefaultsKey.showsUsage) }
    }
    /// Each session's right pane, as the user left it.
    private(set) var sessionPanes: [SessionRef: SessionPaneState] {
        didSet { save(sessionPanes, as: DefaultsKey.sessionPanes) }
    }
    /// The session whose right pane fills the window, hiding the centre.
    var filledPane: SessionRef?
    /// The settings page on show; `nil` while the settings are closed.
    var settings: SettingsPage? {
        didSet {
            if let settings { lastSettingsPage = settings }
            frontChanged()
        }
    }
    /// The page the settings were last on, where they open again.
    private(set) var lastSettingsPage = SettingsPage.general
    /// The machine the Voice page of the settings is about.
    var settingsMachine: UUID?
    /// True when a call the hub has no voice model for led to the Voice page.
    var voiceForCall = false
    var pairing: PairingRequest?
    /// The machine whose rename sheet or removal confirmation is showing.
    var renaming: HubSession?
    var removing: HubSession?
    /// The machine whose relay sheet is showing.
    var relaying: HubSession?
    /// The machine whose connection check is showing.
    var checking: HubSession?
    /// True while the sheet for the relay of this Mac's hub is showing.
    var changingHubRelay = false
    var botSheet: BotSheetRequest?
    /// What the hub warned about each bot it was asked to make or change,
    /// shown above that bot's conversation until the user dismisses it.
    var botWarnings = BotWarnings<UUID>()

    func botWarning(of ref: BotRef) -> String? {
        botWarnings[bot: ref.bot, on: ref.machine]
    }

    /// Records the hub's answer to making or changing a bot: its warning,
    /// or none, which clears the one it had.
    func recordBotWarning(_ warning: String?, of ref: BotRef) {
        botWarnings.record(warning, bot: ref.bot, on: ref.machine)
    }

    func clearBotWarning(of ref: BotRef) {
        botWarnings.clear(bot: ref.bot, on: ref.machine)
    }

    /// True while the Sessions tab shows a new session, with nothing said
    /// in it yet, in the place of its panes.
    var newSession = false {
        didSet { if newSession { show(.sessions) } }
    }
    /// The bot whose routines are on show.
    var routines: BotRef?
    /// The voice call under way; there is one microphone, so one call.
    private(set) var call: Call?
    /// The bot whose removal, or whose new conversation, waits for confirmation.
    var removingBot: BotRef?
    var resettingBot: BotRef?
    /// The bot whose browser's forgetting waits for confirmation.
    var forgettingBrowser: BotRef?
    /// The bot whose memory is on show.
    var memory: BotRef?
    /// The export under way, from the save panel to the file being written.
    var exporting: ExportRequest?
    /// The archive being imported, from the open panel to the new bot.
    var importing: ImportRequest?

    /// A bot to write to a file the user chose.
    struct ExportRequest: Identifiable {
        let bot: BotRef
        let file: URL
        let id = UUID()
    }

    /// An archive the user chose to make a bot from.
    struct ImportRequest: Identifiable {
        let file: URL
        let id = UUID()
    }

    /// The key a problem message asks for, while the sheet that takes it
    /// is open.
    var addingKey: KeyRequest?
    /// The problem message whose technical detail is on show.
    var problemDetail: ProblemRef?

    /// A key a bot's problem can be fixed with: the sentence that asks for
    /// it, and the name the hub's vault keeps it under.
    struct KeyRequest: Identifiable {
        let machine: HubSession
        let sentence: String
        let secret: String
        var id: String { secret }
    }

    /// A problem message in a bot's conversation.
    struct ProblemRef: Hashable, Identifiable {
        let bot: BotRef
        let seq: UInt64
        var id: ProblemRef { self }
    }

    /// What a hub answered to an action that has no form to show it in.
    var failure: Failure?
    /// The hub on this Mac, as far as the app looks after it.
    let localHub = LocalHub()
    let updates = Updates()
    /// The machine the app paired by itself, with the hub on this Mac.
    private(set) var localMachine: UUID? {
        didSet { defaults.set(localMachine?.uuidString, forKey: DefaultsKey.localMachine) }
    }
    /// True while the sheet that pairs a phone is showing.
    var pairingPhone = false
    /// True while the hub's uninstallation waits for confirmation.
    var uninstallingHub = false
    /// The device whose revocation waits for confirmation.
    var revoking: PairedDevice?
    /// The device whose rename sheet is showing.
    var renamingDevice: PairedDevice?

    /// A hub's refusal or failure, in its own words.
    struct Failure: Identifiable {
        let message: String
        let id = UUID()
    }
    /// Approvals whose decision is on its way to the hub.
    private(set) var deciding: Set<ApprovalRef> = []
    /// False while the main window is closed.
    var windowOpen = true {
        didSet {
            if !windowOpen { endCall() }
            frontChanged()
        }
    }
    /// Bumped by menu commands; the views that own the fields move focus.
    private(set) var promptFocusRequests = 0
    private(set) var searchFocusRequests = 0
    /// The latest Find command of the Edit menu; the pane on show acts on it.
    private(set) var findRequest = FindRequest()

    /// A command to the search of what the pane shows: a session's text or
    /// a conversation.
    struct FindRequest: Equatable {
        enum Kind {
            /// Shows the search field and gives it the keyboard.
            case open
            case next, previous
        }

        var kind = Kind.open
        /// Bumped with every command, so the same one twice is two requests.
        var count = 0
    }

    /// The kinds of notification switched on, on this device.
    private(set) var notified = Set(NotificationKind.allCases)
    /// Whether the user let the app notify them, as last looked at; `nil`
    /// before that, and outside an app bundle.
    private(set) var notificationPermission: NotificationPermission?

    enum NotificationPermission {
        case notAsked, allowed, denied
    }

    @ObservationIgnored private let notifier = UserNotifier()
    /// What to notify about and withdraw, from what the hubs report.
    @ObservationIgnored private var planner = NotificationPlanner()
    @ObservationIgnored private var observers: [NSObjectProtocol] = []
    @ObservationIgnored private let defaults = UserDefaults.standard
    @ObservationIgnored private var reconnectTriggers: ReconnectTriggers?
    @ObservationIgnored private var started = false

    init() {
        language = AppLanguage.stored
        tab = defaults.string(forKey: DefaultsKey.tab).flatMap(SidebarTab.init) ?? .sessions
        themeChoice = ThemeChoice.stored
        showsUsage = defaults.object(forKey: DefaultsKey.showsUsage) as? Bool ?? true
        sessionPanes = [:]
        themeChoice.apply()
        machines = loadRecords().map { record in
            HubSession(
                id: record.id, customName: record.name, link: PairingStore.link(for: record.id),
                relay: record.relay, delegate: MacSession())
        }
        localMachine = defaults.string(forKey: DefaultsKey.localMachine).flatMap(UUID.init)
        machines.forEach { machine in
            machine.onThisDevice = machine.id == localMachine
            observe(machine)
        }
        panes = load(DefaultsKey.panes) ?? load("sessionPanes") ?? PaneLayout()
        sessionPanes = load(DefaultsKey.sessionPanes) ?? load("sessionPanes") ?? [:]
        bot = load(DefaultsKey.bot)
        let off = Set(defaults.stringArray(forKey: DefaultsKey.notificationsOff) ?? [])
        notified = Set(NotificationKind.allCases.filter { !off.contains($0.rawValue) })
        planner = NotificationPlanner(enabled: notified)
        notifier.onRespond = { [weak self] id, target, response in
            self?.respond(to: id, about: target, with: response)
        }
        notifier.isInFront = { [weak self] target in self?.isInFront(target) ?? false }
        if !machines.isEmpty { askNotificationPermission() }
        // What the user has in front of them changes with the app's and
        // the window's focus too.
        observers = [
            NSApplication.didBecomeActiveNotification, NSApplication.didResignActiveNotification,
            NSWindow.didBecomeKeyNotification,
        ].map { name in
            NotificationCenter.default.addObserver(forName: name, object: nil, queue: .main) {
                [weak self] _ in
                MainActor.assumeIsolated { self?.frontChanged() }
            }
        }
        reconnectTriggers = ReconnectTriggers { [weak self] in
            self?.machines.forEach { $0.reconnect() }
        }
        updateBadge()
    }

    /// What the app does once its window is up: the hub on this Mac gets
    /// this version's binaries, and a newer release is looked for. Here and
    /// not in `init`, which SwiftUI may run for models it then throws away.
    func start() async {
        guard !started else { return }
        started = true
        await localHub.launch()
        await updates.checkIfDue()
    }

    // MARK: - Machines

    func machine(id: UUID) -> HubSession? {
        machines.first { $0.id == id }
    }

    /// The machine of the selected session or bot, which the Machine menu
    /// acts on.
    var selectedMachine: HubSession? {
        switch selection {
        case .session(let ref): machine(id: ref.machine)
        case .bot(let ref): machine(id: ref.machine)
        case .inbox, nil: nil
        }
    }

    /// Pairs a new machine. The link goes to the keychain before anything
    /// connects, so a machine never exists without its stored credential.
    @discardableResult
    func addMachine(link: String, name: String?) throws -> HubSession {
        let id = UUID()
        _ = try pairingLinkAddress(link: link)
        try PairingStore.save(link, for: id)
        let machine = HubSession(id: id, customName: name, link: link, delegate: MacSession())
        observe(machine)
        machines.append(machine)
        saveRecords()
        askNotificationPermission()
        return machine
    }

    /// Gives an existing machine a new pairing link, e.g. after a revoke.
    func repair(_ machine: HubSession, link: String) throws {
        _ = try pairingLinkAddress(link: link)
        try PairingStore.save(link, for: machine.id)
        try machine.connect(link: link)
    }

    func rename(_ machine: HubSession, to name: String) {
        let name = name.trimmingCharacters(in: .whitespacesAndNewlines)
        machine.customName = name.isEmpty ? nil : name
        saveRecords()
    }

    /// Reaches `machine` through the relay `host` instead of its hub's, or
    /// through the hub's again when `host` is empty.
    func setRelay(_ machine: HubSession, to host: String) throws {
        try machine.setRelay(host)
        saveRecords()
    }

    func remove(_ machine: HubSession) {
        machine.disconnect()
        plan { $0.machineGone(machine.id) }
        if call?.machine === machine { endCall() }
        PairingStore.remove(for: machine.id)
        machines.removeAll { $0.id == machine.id }
        saveRecords()
        panes.forget(machine: machine.id)
        savePanes()
        paneChanged()
        if bot?.machine == machine.id { bot = nil }
        if settingsMachine == machine.id { settingsMachine = nil }
        if localMachine == machine.id { localMachine = nil }
        updateBadge()
    }

    private func observe(_ machine: HubSession) {
        machine.onChange = { [weak self, weak machine] in
            guard let self, let machine else { return }
            self.updateBadge()
            self.endCallIfLost(on: machine)
        }
        machine.onSessions = { [weak self, weak machine] sessions in
            guard let self, let machine else { return }
            let snapshot = self.snapshot(of: machine)
            self.plan { $0.sessions(sessions.map(Self.snapshot(of:)), on: snapshot) }
        }
        machine.onBots = { [weak self, weak machine] bots in
            guard let self, let machine else { return }
            self.botWarnings.prune(after: bots.map(\.name), of: machine.id)
        }
        machine.onReset = { [weak self, weak machine] in
            guard let self, let machine else { return }
            self.plan { $0.machineGone(machine.id) }
        }
        machine.onCallEnded = { [weak self, weak machine] reason in
            guard let call = self?.call, call.machine === machine else { return }
            call.finish(hubReason: reason)
        }
        machine.onNotice = { [weak self, weak machine] notice in
            guard let self, let machine else { return }
            self.announce(notice, from: machine)
        }
        machine.onApprovals = { [weak self, weak machine] approvals in
            guard let self, let machine else { return }
            let list = approvals.map { approval in
                ApprovalSnapshot(
                    id: approval.id, title: approval.title, detail: approval.detail,
                    bot: approval.bot,
                    asker: PendingApproval(machine: machine, approval: approval).asker)
            }
            let snapshot = self.snapshot(of: machine)
            self.plan { $0.approvals(list, on: snapshot) }
            self.updateBadge()
        }
        machine.onAnswered = { [weak self, weak machine] bot, seq in
            guard let self, let machine else { return }
            // On a call with the bot the user hears what comes of it.
            if let call = self.call, call.machine === machine, call.ref.bot == bot { return }
            self.announceReply(of: bot, to: seq, on: machine)
        }
        machine.onChatCleared = { [weak self, weak machine] bot in
            guard let self, let machine else { return }
            self.planner.chatCleared(bot: bot, machine: machine.id)
        }
        machine.onChatSeen = { [weak self, weak machine] bot, seq in
            guard let self, let machine else { return }
            self.plan { $0.chatSeen(bot: bot, upTo: seq, machine: machine.id) }
        }
        machine.onNoticesSeen = { [weak self, weak machine] ids in
            guard let self, let machine else { return }
            self.plan { $0.noticesSeen(ids, machine: machine.id) }
        }
    }

    // MARK: - This Mac

    /// The connection to the hub on this Mac: the one the app paired by
    /// itself, or one paired by hand with the hub that answers here.
    var localConnection: HubSession? {
        localMachine.flatMap(machine(id:))
            ?? (localHub.canPair ? machines.first { $0.address == localHub.ownAddress } : nil)
    }

    /// True while nothing has been made yet: a hub is reached, and no
    /// machine has a bot or a session.
    var isNew: Bool {
        machines.contains { $0.state == .connected }
            && machines.allSatisfy { $0.bots.isEmpty && $0.sessions.isEmpty }
    }

    /// Sets up the hub on this Mac, or takes the one that runs here, and
    /// pairs the app with it.
    func setUpThisMac() {
        changeHub {
            try await self.localHub.setUp()
            try await self.pairWithLocalHub()
        }
    }

    func startHub() {
        changeHub { try await self.localHub.start() }
    }

    func stopHub() {
        changeHub { try await self.localHub.stop() }
    }

    func setHubStartsAtLogin(_ atLogin: Bool) {
        changeHub { try await self.localHub.setStartsAtLogin(atLogin) }
    }

    /// Has the hub listen on another address, and the app follow it there.
    func setHubListen(_ address: String) {
        changeHub {
            try await self.localHub.setListen(address)
            try await self.pairWithLocalHub()
        }
    }

    /// Has the hub on this Mac use the relay `host`, or none. The devices
    /// paired with it hear of the change and follow.
    func setHubRelay(_ host: String?) {
        changeHub { try await self.localHub.setRelay(host) }
    }

    /// Removes the hub the app set up, and this Mac from the machines: its
    /// bots stay in the hub's directory and are there again with a new hub.
    func uninstallHub() {
        changeHub {
            try await self.localHub.uninstall()
            if let machine = self.localMachine.flatMap(self.machine(id:)) { self.remove(machine) }
        }
    }

    func installCommandLine() {
        changeHub { try await self.localHub.installCommandLine() }
    }

    func removeCommandLine() {
        changeHub { try self.localHub.removeCommandLine() }
    }

    func revoke(_ device: PairedDevice) {
        changeHub { try await self.localHub.revoke(device) }
    }

    func rename(_ device: PairedDevice, to name: String) {
        changeHub { try await self.localHub.renameDevice(device, to: name) }
    }

    /// Pairs a machine again. With the hub on this Mac the app does it by
    /// itself; for any other the user brings a new link.
    func pairAgain(_ machine: HubSession) {
        guard machine.id == localMachine, localHub.canPair else {
            pairing = .repair(machine)
            return
        }
        Task {
            await report { try await self.pairWithLocalHub(anew: true) }
        }
    }

    /// One change to the hub at a time; why one failed is kept by the hub's
    /// model, which the views that offer the changes show. A connection
    /// waiting out its backoff tries the hub again at once.
    private func changeHub(_ change: @escaping () async throws -> Void) {
        Task {
            await localHub.perform(change)
            localConnection?.reconnect()
        }
    }

    /// Pairs the app with the hub on this Mac. The app has the hub's own
    /// program make the link and puts it into the Keychain; nobody sees
    /// it. A pairing that exists is kept, and follows the hub's address.
    private func pairWithLocalHub(anew: Bool = false) async throws {
        let address = localHub.ownAddress
        let known = localConnection
        if !anew, let known, let link = PairingStore.link(for: known.id) {
            let old = "mphant://\(try pairingLinkAddress(link: link))/"
            if known.address != address, link.hasPrefix(old) {
                try repair(known, link: "mphant://\(address)/" + link.dropFirst(old.count))
            }
            return
        }
        let link = try await localHub.pair(
            device: HubInstall.device, control: true, address: address, replacing: true)
        let machine = try known ?? addMachine(link: link, name: nil)
        if known != nil { try repair(machine, link: link) }
        machine.onThisDevice = true
        localMachine = machine.id
    }

    // MARK: - Sessions

    /// The machine's sessions matching the search, in the hub's order.
    func sessions(of machine: HubSession) -> [Session] {
        machine.sessions.filter { matchesSearch($0, on: machine) }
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

    /// Brings a tab forward, from a menu command or a notification.
    func show(_ tab: SidebarTab) {
        settings = nil
        showingInbox = false
        self.tab = tab
    }

    /// Opens the Voice page of the settings for a machine.
    func showVoiceSettings(for machine: HubSession?, forCall: Bool = false) {
        settingsMachine = machine?.id
        voiceForCall = forCall
        settings = .voice
    }

    /// A session's right pane as the user left it.
    func pane(of session: SessionRef) -> SessionPaneState {
        sessionPanes[session] ?? SessionPaneState()
    }

    func updatePane(of session: SessionRef, _ change: (inout SessionPaneState) -> Void) {
        var pane = pane(of: session)
        change(&pane)
        if !pane.open, filledPane == session { filledPane = nil }
        sessionPanes[session] = pane
    }

    /// Opens or closes the selected session's right pane.
    func togglePane() {
        guard !showingInbox, tab == .sessions, let ref = session else { return }
        updatePane(of: ref) { $0.open.toggle() }
    }

    /// Whether the selected session's machine can open a herdr pane for it.
    var canOpenHerdrPane: Bool {
        guard !showingInbox, tab == .sessions, settings == nil, let ref = session,
            let machine = machine(id: ref.machine)
        else { return false }
        return machine.control && machine.state == .connected
            && machine.session(id: ref.session) != nil
    }

    /// Opens a shell in a new herdr pane beside the selected session, on
    /// its machine, in its folder.
    func openHerdrPane() {
        guard canOpenHerdrPane, let ref = session, let machine = machine(id: ref.machine)
        else { return }
        Task { await report { try await machine.openPane(beside: ref.session) } }
    }

    /// A call belongs to the chat it was started from: it ends when that
    /// chat is no longer what the pane shows.
    private func paneChanged() {
        if let call, selection != .bot(call.ref) { endCall() }
        frontChanged()
    }

    /// Moves the selection through the sessions in sidebar order.
    func selectSession(offset: Int) {
        let refs = machines.flatMap { machine in
            sessions(of: machine).map { SessionRef(machine: machine.id, session: $0.id) }
        }
        guard !refs.isEmpty else { return }
        let current = session.flatMap(refs.firstIndex(of:))
        let next =
            if let current {
                min(max(current + offset, 0), refs.count - 1)
            } else {
                offset > 0 ? 0 : refs.count - 1
            }
        session = refs[next]
        show(.sessions)
    }

    // MARK: - Panes

    /// Whether a pane command would do anything now.
    func canPerform(_ command: PaneCommand) -> Bool {
        guard !showingInbox, tab == .sessions, settings == nil else { return false }
        switch command {
        case .split: return true
        case .focus(let move): return panes.target(move) != nil
        case .resize(let direction, _): return panes.canResize(toward: direction)
        case .equalize, .close: return panes.count > 1
        }
    }

    /// Does what a menu command or a key asks of the panes. False when it
    /// could do nothing, so the key can go on to what has the focus.
    @discardableResult
    func perform(_ command: PaneCommand) -> Bool {
        guard canPerform(command) else { return false }
        switch command {
        case .split(let direction):
            panes.split(direction)
        case .focus(let move):
            if let target = panes.target(move) { panes.focus(target) }
        case .resize(let direction, let points):
            panes.resize(toward: direction, by: CGFloat(points), in: paneArea)
        case .equalize:
            panes.equalize()
        case .close:
            panes.close(panes.focused)
        }
        savePanes()
        switch command {
        case .split, .focus, .close:
            // The keyboard follows the focus, away from the pane it was in.
            MiniphantApp.window?.makeFirstResponder(nil)
            paneKeyboardRequest = PaneKeyboardRequest(
                pane: panes.focused, count: paneKeyboardRequest.count + 1)
            paneChanged()
        case .resize, .equalize:
            break
        }
        return true
    }

    /// Focuses the pane the user clicked in; the click itself places the keyboard.
    func focusPane(_ id: UUID) {
        guard id != panes.focused else { return }
        panes.focus(id)
        savePanes()
        paneChanged()
    }

    /// Moves a line between panes while it is dragged; `extent` is the size
    /// of what the line divides, along the drag.
    func setRatio(_ ratio: Double, of split: UUID, extent: CGFloat) {
        panes.setRatio(ratio, of: split, extent: extent)
    }

    /// A line between panes was let go of where it now stays.
    func paneResized() {
        savePanes()
    }

    private func savePanes() {
        save(panes, as: DefaultsKey.panes)
    }

    func focusPrompt() {
        promptFocusRequests += 1
    }

    func focusSearch() {
        show(.sessions)
        searching = true
        searchFocusRequests += 1
    }

    func endSearch() {
        searchText = ""
        searching = false
    }

    /// Whether the pane shows something to search in: a session's text or
    /// a bot's conversation.
    var canFind: Bool {
        guard settings == nil else { return false }
        switch selection {
        case .session(let ref): return machine(id: ref.machine)?.session(id: ref.session) != nil
        case .bot(let ref): return machine(id: ref.machine)?.bot(named: ref.bot) != nil
        case .inbox, nil: return false
        }
    }

    func find(_ kind: FindRequest.Kind) {
        findRequest = FindRequest(kind: kind, count: findRequest.count + 1)
    }

    private func matchesSearch(_ session: Session, on machine: HubSession) -> Bool {
        let query = searchText.trimmingCharacters(in: .whitespaces)
        guard !query.isEmpty else { return true }
        return [
            session.agent, session.displayTitle, session.workspace, session.cwd ?? "",
            machine.name,
        ]
        .contains { $0.localizedCaseInsensitiveContains(query) }
    }

    // MARK: - New sessions

    /// Machines a session can be opened on: connected, with control access.
    var machinesForNewSession: [HubSession] {
        machines.filter { $0.state == .connected && $0.control }
    }

    /// The folders New session offers on `machine`: where sessions were
    /// opened from this Mac, most recent first, then where its sessions work.
    func sessionFolders(on machine: HubSession) -> [String] {
        SessionRules.sessionFolders(
            recent: recentFolders(on: machine), working: machine.sessions.map(\.cwd))
    }

    /// Opens a session in herdr on `machine`, sends it `prompt` as its first
    /// message, and selects it in the Sessions tab. herdr answers once the
    /// agent takes input. When the harness asks something first, the
    /// session is selected all the same, with `prompt` in its composer. A
    /// plain shell is no agent, so it only opens in herdr.
    func openSession(
        on machine: HubSession, in folder: String, harness: String?, prompt: String?
    ) async throws {
        let opened = try await machine.openSession(in: folder, harness: harness, text: prompt)
        defaults.set(
            rememberingFolder(folder, in: recentFolders(on: machine)),
            forKey: DefaultsKey.sessionFolders(machine.id))
        if harness != nil {
            let ref = SessionRef(machine: machine.id, session: opened.session)
            if let note = opened.unsent, let prompt {
                unsent[ref] = UnsentMessage(text: prompt, note: note)
            }
            self.session = ref
        }
        newSession = false
        show(.sessions)
    }

    /// A first message a new session did not take yet, for its composer.
    struct UnsentMessage: Equatable {
        let text: String
        /// Why it was not sent, one line under the composer.
        let note: String
    }

    /// First messages waiting in their sessions' composers until sent.
    var unsent: [SessionRef: UnsentMessage] = [:]

    private func recentFolders(on machine: HubSession) -> [String] {
        defaults.stringArray(forKey: DefaultsKey.sessionFolders(machine.id)) ?? []
    }

    // MARK: - Bots

    /// Machines a bot can be created on: connected, with control access.
    var machinesForNewBot: [HubSession] {
        machines.filter { $0.state == .connected && $0.control }
    }

    /// Starts a voice call with a bot, ending the one under way. A machine
    /// without a voice model gets its voice settings instead.
    func startCall(_ ref: BotRef) {
        guard let machine = machine(id: ref.machine), machine.state == .connected, machine.control
        else { return }
        endCall()
        let call = Call(machine: machine, ref: ref)
        self.call = call
        Task {
            do {
                guard try await machine.voice() != nil else {
                    // Unless the user has moved on while the hub answered.
                    if self.call === call {
                        endCall()
                        showVoiceSettings(for: machine, forCall: true)
                    }
                    return
                }
            } catch {
                call.finish(error.userMessage)
                return
            }
            await call.start()
        }
    }

    func endCall() {
        call?.end()
        call = nil
    }

    /// A call cannot go on without its bot. A lost connection ends it
    /// through the hub's own report.
    private func endCallIfLost(on machine: HubSession) {
        guard let call, call.machine === machine, machine.bot(named: call.ref.bot) == nil else {
            return
        }
        endCall()
    }

    func stopBot(_ ref: BotRef) {
        guard let machine = machine(id: ref.machine) else { return }
        Task {
            await report { try await machine.stop(ref.bot) }
        }
    }

    func startNewChat(_ ref: BotRef) {
        guard let machine = machine(id: ref.machine) else { return }
        Task {
            await report { try await machine.newChat(with: ref.bot) }
        }
    }

    func removeBot(_ ref: BotRef) {
        guard let machine = machine(id: ref.machine) else { return }
        Task {
            let removed = await report { try await machine.removeBot(ref.bot) }
            guard removed else { return }
            if bot == ref { bot = nil }
            clearBotWarning(of: ref)
        }
    }

    /// Shows the bot's browser in place of its conversation.
    func showBrowser(_ ref: BotRef) {
        bot = ref
        botBrowser = ref
        show(.bots)
    }

    /// Closes the bot's browser and deletes its profile.
    func forgetBrowser(_ ref: BotRef) {
        guard let machine = machine(id: ref.machine) else { return }
        Task {
            await report { try await machine.forgetBrowser(of: ref.bot) }
        }
    }

    /// Asks where the bot's archive goes, then writes it there.
    func exportBot(_ ref: BotRef) {
        let panel = NSSavePanel()
        panel.allowedContentTypes = [.zip]
        panel.nameFieldStringValue = "\(ref.bot).zip"
        panel.message =
            "The archive holds the bot's conversation and memory. Keep it where only you can read it."
        panel.prompt = "Export"
        present(panel) { [weak self] url in
            self?.exporting = ExportRequest(bot: ref, file: url)
        }
    }

    /// Asks for a bot's archive, then imports it.
    func importBot() {
        let panel = NSOpenPanel()
        panel.allowedContentTypes = [.zip]
        panel.allowsMultipleSelection = false
        panel.canChooseDirectories = false
        panel.prompt = "Import"
        present(panel) { [weak self] url in
            self?.importing = ImportRequest(file: url)
        }
    }

    /// Shows a file panel over the main window, or alone without one.
    private func present(_ panel: NSSavePanel, chosen: @escaping (URL) -> Void) {
        let handler: (NSApplication.ModalResponse) -> Void = { response in
            guard response == .OK, let url = panel.url else { return }
            chosen(url)
        }
        if let window = NSApp.windows.first(where: {
            $0.identifier?.rawValue == MiniphantApp.windowID && $0.isVisible
        }) {
            panel.beginSheetModal(for: window, completionHandler: handler)
        } else {
            panel.begin(completionHandler: handler)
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
            failure = Failure(message: error.userMessage)
            return false
        }
    }

    // MARK: - Approvals

    /// Everything that waits for the user's decision, across all machines.
    var approvals: [PendingApproval] {
        machines.flatMap { machine in
            machine.approvals.map { PendingApproval(machine: machine, approval: $0) }
        }
    }

    /// What the inbox counts: sessions and approvals that wait for the user.
    var inboxCount: Int {
        waiting.count + machines.reduce(0) { $0 + $1.approvals.count }
    }

    func decide(_ ref: ApprovalRef, allow: Bool) {
        guard let machine = machine(id: ref.machine), !deciding.contains(ref) else { return }
        deciding.insert(ref)
        Task {
            await report { try await machine.decide(ref.id, allow: allow) }
            deciding.remove(ref)
        }
    }

    // MARK: - Notifications

    /// Switches a kind of notification on or off on this device.
    func setNotifies(_ kind: NotificationKind, _ on: Bool) {
        if on { notified.insert(kind) } else { notified.remove(kind) }
        defaults.set(
            NotificationKind.allCases.filter { !notified.contains($0) }.map(\.rawValue),
            forKey: DefaultsKey.notificationsOff)
        plan { $0.setEnabled(kind, on) }
    }

    /// Looks again at whether the user lets the app notify them.
    func refreshNotificationPermission() async {
        notificationPermission =
            switch await notifier.authorization() {
            case .notDetermined: .notAsked
            case .denied: .denied
            case .authorized, .provisional, .ephemeral: .allowed
            case nil: nil
            @unknown default: .allowed
            }
    }

    /// Asks the user to let the app notify them, the first time.
    func askNotificationPermission() {
        Task {
            await notifier.requestAuthorization()
            await refreshNotificationPermission()
        }
    }

    /// What the user has in front of them in the app, if it is in front.
    private var inFront: InFront? {
        guard windowOpen, settings == nil, NSApp.isActive, NSApp.keyWindow != nil else {
            return nil
        }
        return switch selection {
        case .session(let ref): .session(machine: ref.machine, session: ref.session)
        // The bot's page and its browser hide its conversation.
        case .bot(let ref):
            botPage == ref || botBrowser == ref ? nil : .bot(machine: ref.machine, bot: ref.bot)
        case .inbox: .inbox
        case nil: nil
        }
    }

    /// Whether the user is looking at what a notification is about.
    private func isInFront(_ target: NotificationTarget) -> Bool {
        switch (target, inFront) {
        case (.session(let machine, let session), .session(let front, let shown)):
            machine == front && session == shown
        case (.bot(let machine, let bot), .bot(let front, let shown)):
            machine == front && bot == shown
        case (.approval, .inbox): true
        default: false
        }
    }

    /// What was notified about what is now in front goes.
    private func frontChanged() {
        plan()
    }

    /// Hands an event to the planner, with what is in front now, and does
    /// what it decides.
    private func plan(
        _ event: (inout NotificationPlanner) -> [NotificationEffect] = { _ in [] }
    ) {
        var effects = planner.setInFront(inFront)
        effects += event(&planner)
        for effect in effects {
            switch effect {
            case .post(let note): notifier.post(note)
            case .withdraw(let ids): notifier.withdraw(ids)
            case .readQuestion(let machine, let session): readQuestion(of: session, on: machine)
            case .seenNotice(let machine, let notice): self.machine(id: machine)?.seenNotice(notice)
            }
        }
    }

    /// Reads what a waiting session asks, for its notification, which is
    /// up already and not held back for this.
    private func readQuestion(of session: String, on id: UUID) {
        guard let machine = machine(id: id) else { return }
        Task {
            guard
                let text = try? await machine.read(
                    session: session, lines: NotificationPlanner.questionLines)
            else { return }
            plan { $0.question(text, session: session, machine: id) }
        }
    }

    private func snapshot(of machine: HubSession) -> MachineSnapshot {
        MachineSnapshot(id: machine.id, name: machine.name, control: machine.control)
    }

    private static func snapshot(of session: Session) -> SessionSnapshot {
        let status: SessionSnapshot.Status =
            switch session.state {
            case .blocked: .blocked
            case .done: .done
            case .working, .idle, .unknown: .other
            }
        return SessionSnapshot(
            id: session.id, agent: session.agent, title: session.displayTitle,
            workspace: session.workspace, status: status)
    }

    /// Tells the user a bot answered: the user, or one of its routines.
    private func announceReply(of bot: String, to seq: UInt64, on machine: HubSession) {
        let chat = machine.chat(for: bot)
        guard let reply = chat.lastReply else { return }
        let routine = chat.messages.first { $0.seq == seq && $0.role == .routine }
        let snapshot = ReplySnapshot(
            seq: reply.seq,
            text: reply.role == .bot ? Markdown.plainText(reply.text, limit: 240) : reply.text,
            routine: routine.map { Markdown.plainText($0.text, limit: 60) })
        let title = machine.bot(named: bot)?.title ?? bot
        let machineSnapshot = self.snapshot(of: machine)
        plan { $0.answered(snapshot, bot: bot, title: title, on: machineSnapshot) }
    }

    /// Something a bot or another device wants the user to see now.
    private func announce(_ notice: Notice, from machine: HubSession) {
        let snapshot = NoticeSnapshot(
            id: notice.id, title: notice.title, body: notice.body, bot: notice.bot,
            botTitle: notice.bot.flatMap { machine.bot(named: $0)?.title })
        let machineSnapshot = self.snapshot(of: machine)
        plan { $0.notice(snapshot, on: machineSnapshot) }
        // Its banner is shown to the user at the app.
        if NSApp.isActive, windowOpen { machine.seenNotice(notice.id) }
    }

    /// Says that the user is looking at the end of the bot's conversation,
    /// when they are: what was notified about it is withdrawn everywhere.
    func chatSeen(_ ref: BotRef) {
        guard isInFront(.bot(machine: ref.machine, bot: ref.bot)),
            let machine = machine(id: ref.machine),
            let last = machine.chat(for: ref.bot).messages.last
        else { return }
        machine.seen(ref.bot, upTo: last.seq)
    }

    private func respond(
        to id: String, about target: NotificationTarget?, with response: UserNotifier.Response
    ) {
        switch response {
        case .open:
            plan { $0.opened(id) }
            open(target)
        case .decide(let allow):
            guard case .approval(let machine, let approval) = target else { return }
            decide(ApprovalRef(machine: machine, id: approval), allow: allow)
        case .answer(let key):
            guard case .session(let machine, let session) = target else { return }
            answer(key, to: session, on: machine)
        }
    }

    /// Answers a waiting session from its notification, without the app
    /// coming forward; if the answer does not arrive, the notification
    /// says why.
    private func answer(_ key: String, to session: String, on id: UUID) {
        guard let machine = machine(id: id) else { return }
        Task {
            do {
                try await machine.press([key], session: session)
            } catch {
                plan { $0.unanswered(session: session, machine: id, problem: error.userMessage) }
            }
        }
    }

    /// Brings up what a clicked notification is about.
    private func open(_ target: NotificationTarget?) {
        switch target {
        case .session(let machine, let session):
            self.session = SessionRef(machine: machine, session: session)
            show(.sessions)
        case .bot(let machine, let bot):
            self.bot = BotRef(machine: machine, bot: bot)
            botPage = nil
            botBrowser = nil
            show(.bots)
        case .approval(let machine, let id):
            // Approvals from every machine are answered in the inbox.
            inboxFocus = .approval(ApprovalRef(machine: machine, id: id))
            openInbox()
        case nil:
            break
        }
        NSApp.activate()
        MiniphantApp.showWindow()
    }

    private func updateBadge() {
        let count = inboxCount
        NSApplication.shared.dockTile.badgeLabel = count > 0 ? String(count) : nil
    }

    // MARK: - Persistence

    /// What is remembered about a machine outside the keychain. The pairing
    /// link itself is never written here.
    private struct MachineRecord: Codable {
        let id: UUID
        var name: String?
        /// The relay chosen for the machine in this app, over its hub's.
        var relay: String?
    }

    private enum DefaultsKey {
        static let machines = "machines"
        /// The panes of the Sessions tab of the window.
        static let panes = "windowPaneLayout"
        static let bot = "selectedBot"
        static let tab = "tab"
        static let localMachine = "localMachine"
        /// The kinds of notification switched off on this device.
        static let notificationsOff = "notificationsOff"
        /// Whether the sidebar shows the engines' usage windows.
        static let showsUsage = "showsUsage"
        /// Each session's right pane: open, its tab and its width.
        static let sessionPanes = "sessionRightPanes"
        /// The folders sessions were last opened in on a machine.
        static func sessionFolders(_ machine: UUID) -> String { "sessionFolders.\(machine)" }
    }

    private func loadRecords() -> [MachineRecord] {
        guard let data = defaults.data(forKey: DefaultsKey.machines) else { return [] }
        return (try? JSONDecoder().decode([MachineRecord].self, from: data)) ?? []
    }

    private func saveRecords() {
        let records = machines.map {
            MachineRecord(id: $0.id, name: $0.customName, relay: $0.relay)
        }
        defaults.set(try? JSONEncoder().encode(records), forKey: DefaultsKey.machines)
    }

    private func load<Value: Decodable>(_ key: String) -> Value? {
        guard let data = defaults.data(forKey: key) else { return nil }
        return try? JSONDecoder().decode(Value.self, from: data)
    }

    private func save<Value: Encodable>(_ value: Value?, as key: String) {
        defaults.set(value.flatMap { try? JSONEncoder().encode($0) }, forKey: key)
    }
}
