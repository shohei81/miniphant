import AppKit
import DeviceRules
import HubSession
import MphantFFI
import NotificationRules
import Observation

/// The app's state apart from its windows (`DeskModel`): machines, the
/// hub on this Mac, notifications, settings and sheets.
@MainActor
@Observable
final class AppModel {
    private(set) var machines: [HubSession] = []

    /// The pages of the settings.
    enum SettingsPage: String, CaseIterable, Identifiable {
        case general, keys, notifications, machines, devices, relay, about

        var id: String { rawValue }

        func title(in lang: AppLanguage.ResolvedLanguage) -> String {
            switch self {
            case .general: lang.t("General", "一般")
            case .keys: lang.t("Keys", "キー")
            case .notifications: lang.t("Notifications", "通知")
            case .machines: lang.t("Machines", "マシン")
            case .devices: lang.t("Devices", "デバイス")
            case .relay: lang.t("Relay", "中継")
            case .about: lang.t("About", "情報")
            }
        }

        var icon: Glyph {
            switch self {
            case .general: .settings
            case .keys: .keyboard
            case .notifications: .bell
            case .machines: .server
            case .devices: .smartphone
            case .relay: .waypoints
            case .about: .info
            }
        }
    }

    var language: AppLanguage {
        didSet {
            language.save()
            planner.words = language.resolved == .ja ? .japanese : .english
            desk.setLanguage()
        }
    }

    /// The windows, their terminals and the keys.
    @ObservationIgnored private(set) lazy var desk = DeskModel(app: self)
    /// What agents and devices wanted the user to see, until they are seen:
    /// the newest first.
    private(set) var notices: [ShownNotice] = []

    struct ShownNotice: Identifiable {
        let machine: UUID
        let notice: Notice
        var id: String { "\(machine)/\(notice.id)" }
    }

    /// The theme the app wears.
    var themeChoice: ThemeChoice {
        didSet {
            themeChoice.store()
            applyTheme()
        }
    }
    /// Gives the app its appearance: what the configuration file says goes
    /// before the choice made in the settings.
    func applyTheme() {
        switch desk.options.theme {
        case .system: themeChoice.apply()
        case .light: ThemeChoice.light.apply()
        case .dark: ThemeChoice.dark.apply()
        }
    }
    /// Whether the sidebar shows how much of each engine's usage windows
    /// is left.
    var showsUsage: Bool {
        didSet { defaults.set(showsUsage, forKey: DefaultsKey.showsUsage) }
    }
    /// The settings page on show; `nil` while the settings are closed.
    var settings: SettingsPage? {
        didSet {
            if let settings { lastSettingsPage = settings }
            frontChanged()
            desk.placeKeyboard()
        }
    }
    /// The page the settings were last on, where they open again.
    private(set) var lastSettingsPage = SettingsPage.general
    /// The machine whose rename sheet or removal confirmation is showing.
    var renaming: HubSession?
    var removing: HubSession?
    /// The machine whose connection check is showing.
    var checking: HubSession?
    /// What a hub answered to an action that has no form to show it in.
    var failure: Failure?
    /// The hub on this Mac, as far as the app looks after it.
    let localHub = LocalHub()
    let updates = Updates()
    /// The machine of the hub on this Mac, which the app joined by itself.
    private(set) var localMachine: UUID? {
        didSet { defaults.set(localMachine?.uuidString, forKey: DefaultsKey.localMachine) }
    }
    /// Whether computers on the same network may find this Mac while the app
    /// is open, and ask to connect.
    var visibleNearby: Bool {
        didSet {
            defaults.set(visibleNearby, forKey: DefaultsKey.visibleNearby)
            localConnection?.setVisible(visibleNearby)
        }
    }
    /// True while the hub's uninstallation waits for confirmation.
    var uninstallingHub = false
    /// The device whose removal waits for confirmation, and from where.
    var revoking: Revocation?
    /// The device whose rename sheet is showing.
    var renamingDevice: PairedDevice?

    struct Revocation: Identifiable {
        let device: PairedDevice
        let machines: [DeviceMachine]
        var id: String { device.id }
    }

    /// A hub's refusal or failure, in its own words.
    struct Failure: Identifiable {
        let message: String
        let id = UUID()
    }
    /// False while the main window is closed.
    var windowOpen = true {
        didSet { frontChanged() }
    }
    /// The kinds of notification switched on, on this device.
    private(set) var notified = Set(NotificationKind.allCases)
    /// Whether the user let the app notify them, as last looked at; `nil`
    /// before that, and outside an app bundle.
    private(set) var notificationPermission: NotificationPermission?

    enum NotificationPermission {
        case notAsked, allowed, denied
    }

    /// This Mac's own end of the way to other machines, one for the app.
    @ObservationIgnored let device: Device
    /// Why the key machines know this Mac by could not be read. No machine is
    /// added meanwhile: its login would be worth nothing the next time.
    @ObservationIgnored private var keyFailure: (any Error)?
    /// The hosts of the machines that are reached through `ssh`.
    @ObservationIgnored private var hosts: [UUID: String] = [:]
    /// When each machine that does not answer last did.
    private(set) var answeredAt: [UUID: Date] = [:]
    @ObservationIgnored private var answering: Set<UUID> = []
    /// What the machines call themselves, as it was last written down.
    @ObservationIgnored private var keptNames: [UUID: String] = [:]

    @ObservationIgnored private let notifier = UserNotifier()
    /// What to notify about and withdraw, from what the hubs report.
    @ObservationIgnored private var planner = NotificationPlanner()
    /// What waiting sessions asked as their notifications have it.
    @ObservationIgnored private var asked: [SessionRef: Question] = [:]
    @ObservationIgnored private var observers: [NSObjectProtocol] = []
    @ObservationIgnored private let defaults = UserDefaults.standard
    @ObservationIgnored private var reconnectTriggers: ReconnectTriggers?
    @ObservationIgnored private var started = false

    init() {
        language = AppLanguage.stored
        themeChoice = ThemeChoice.stored
        showsUsage = defaults.object(forKey: DefaultsKey.showsUsage) as? Bool ?? true
        visibleNearby = defaults.object(forKey: DefaultsKey.visibleNearby) as? Bool ?? true
        do {
            device = try Device(key: SecretStore.deviceKey())
        } catch {
            keyFailure = error
            device = try! Device(key: generateDeviceKey())
        }
        themeChoice.apply()
        for record in loadRecords() {
            hosts[record.id] = record.host
            answeredAt[record.id] = record.answeredAt
            machines.append(
                session(record.id, named: record.name, hub: record.hubName))
        }
        localMachine = defaults.string(forKey: DefaultsKey.localMachine).flatMap(UUID.init)
        machines.forEach(observe)
        localConnection?.setVisible(visibleNearby)
        let off = Set(defaults.stringArray(forKey: DefaultsKey.notificationsOff) ?? [])
        notified = Set(NotificationKind.allCases.filter { !off.contains($0.rawValue) })
        planner = NotificationPlanner(
            enabled: notified, words: language.resolved == .ja ? .japanese : .english)
        notifier.onRespond = { [weak self] id, target, response in
            self?.respond(to: id, about: target, with: response)
        }
        notifier.isInFront = { [weak self] target in self?.inFront.contains(target) ?? false }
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
        observers.append(
            NotificationCenter.default.addObserver(
                forName: NSApplication.willTerminateNotification, object: nil, queue: .main
            ) { [weak self] _ in
                // Those that answer now did so until now.
                MainActor.assumeIsolated { self?.saveRecords() }
            })
        reconnectTriggers = ReconnectTriggers { [weak self] in
            self?.device.networkChanged()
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
        desk.start()
        await localHub.launch()
        // An update replaces the hub, and the connection may have met the one
        // before, for which it waits long.
        localConnection?.reconnect()
        await joinAgainIfNeeded()
        await updates.checkIfDue()
    }

    // MARK: - Machines

    func machine(id: UUID) -> HubSession? {
        machines.first { $0.id == id }
    }

    func machine(id: String) -> HubSession? {
        UUID(uuidString: id).flatMap(machine(id:))
    }

    /// The one of the user's machines a login leads to, by the certificate of
    /// its hub: what a machine calls itself proves nothing.
    func machine(of login: String) -> HubSession? {
        guard let id = try? loginMachineId(login: login) else { return nil }
        return machines.first { $0.machineId == id }
    }

    private func session(_ id: UUID, named name: String?, hub: String? = nil) -> HubSession {
        let login = SecretStore.logins.text(id)
        return if let host = hosts[id] {
            HubSession(
                id: id, customName: name, hubName: hub, login: login, host: host, device: device,
                delegate: MacSession())
        } else {
            HubSession(
                id: id, customName: name, hubName: hub, login: login, device: device,
                delegate: MacSession())
        }
    }

    /// The hub on this Mac runs behind it, not elsewhere.
    func isThisMac(_ machine: HubSession) -> Bool {
        machine.isLocal || machine.id == localMachine
    }

    /// The host of the user's SSH configuration a machine is reached at.
    func host(of machine: HubSession) -> String? { hosts[machine.id] }

    /// Connects to the machine a login leads to; through `ssh`, when it is
    /// one of a `host`. The login goes to the keychain before anything
    /// connects, so a machine never exists without it. One the app has
    /// already, also as `known`, keeps its name and takes the new login. A new
    /// one that is `called` like another gets a number behind its name.
    @discardableResult
    func connect(
        login: String, host: String? = nil, known: HubSession? = nil, called: String? = nil
    ) throws -> HubSession {
        // Says so when it is no login at all.
        _ = try loginMachineId(login: login)
        let known = known ?? machine(of: login)
        // The hub beside the app is reached best as it is.
        if let known, known.isLocal, !loginIsLocal(login: login) { return known }
        let id = known?.id ?? UUID()
        try SecretStore.logins.save(login, for: id)
        hosts[id] = host
        if let known {
            if let host {
                try known.connect(login: login, host: host)
            } else {
                try known.connect(login: login)
            }
            saveRecords()
            desk.machinesChanged()
            return known
        }
        let own = called.map { freeMachineName(name: $0, taken: machines.map(\.name)) }
        let machine = session(id, named: nil, hub: own)
        observe(machine)
        machines.append(machine)
        saveRecords()
        desk.machinesChanged()
        askNotificationPermission()
        return machine
    }

    /// Throws while no machine can be added: this Mac's key is not known.
    func checkKey() throws {
        if let keyFailure { throw keyFailure }
    }

    /// A machine introduced this Mac to the user's other ones: connects to
    /// those it does not have.
    private func meet(_ introduced: [Introduced]) {
        guard keyFailure == nil else { return }
        let known = machines.compactMap(\.machineId)
        Task {
            let came = await device.enrollWithAll(
                machines: introduced, known: known, name: HubInstall.thisMac, kind: .computer)
            var added: [String] = []
            for case .enrolled(let enrolled) in came {
                let isNew = machine(of: enrolled.login) == nil
                await report {
                    let machine = try self.connect(
                        login: enrolled.login, called: enrolled.machine)
                    if isNew { added.append(machine.name) }
                }
            }
            // Nobody was asked about each of them, so they are named.
            if !added.isEmpty { desk.say(Self.addedToo(added, in: language.resolved)) }
        }
    }

    static func addedToo(_ names: [String], in lang: AppLanguage.ResolvedLanguage) -> String {
        lang.t(
            "\(names.joined(separator: ", ")) \(names.count == 1 ? "was" : "were") added too",
            "\(names.joined(separator: "、"))も追加しました")
    }

    /// A link was opened that adds a machine: the picker asks before it is
    /// taken. Whoever wrote it, it may only be an invitation.
    func open(_ url: URL) {
        settings = nil
        MiniphantApp.showWindow()
        do {
            _ = try invitationMachineId(link: url.absoluteString)
        } catch {
            return desk.say(connectProblem(error, name: nil), error: true)
        }
        desk.addMachine(link: url.absoluteString)
    }

    func rename(_ machine: HubSession, to name: String) {
        let name = name.trimmingCharacters(in: .whitespacesAndNewlines)
        machine.customName = name.isEmpty ? nil : name
        saveRecords()
        desk.machinesChanged()
    }

    func remove(_ machine: HubSession) {
        machine.disconnect()
        plan { $0.machineGone(machine.id) }
        SecretStore.logins.remove(machine.id)
        machines.removeAll { $0.id == machine.id }
        hosts[machine.id] = nil
        answeredAt[machine.id] = nil
        answering.remove(machine.id)
        saveRecords()
        notices.removeAll { $0.machine == machine.id }
        desk.machineReset(machine.id)
        desk.machinesChanged()
        if localMachine == machine.id { localMachine = nil }
        updateBadge()
    }

    private func observe(_ machine: HubSession) {
        machine.onChange = { [weak self, weak machine] in
            guard let self else { return }
            if let machine { self.noteAnswer(of: machine) }
            self.updateBadge()
            self.desk.machinesChanged()
        }
        machine.onDeviceAdded = { [weak self, weak machine] added in
            guard let machine else { return }
            self?.desk.deviceAdded(added, to: machine)
        }
        machine.onIntroduced = { [weak self] in self?.meet($0) }
        machine.otherNames = { [weak self, weak machine] in
            (self?.machines ?? []).filter { $0 !== machine }.map(\.name)
        }
        machine.onSessions = { [weak self, weak machine] sessions in
            guard let self, let machine else { return }
            if self.keptNames[machine.id] != machine.hubName { self.saveRecords() }
            let snapshot = self.snapshot(of: machine)
            self.plan { $0.sessions(sessions.map(Self.snapshot(of:)), on: snapshot) }
        }
        machine.onReset = { [weak self, weak machine] in
            guard let self, let machine else { return }
            self.plan { $0.machineGone(machine.id) }
            self.desk.machineReset(machine.id)
        }
        machine.onNotice = { [weak self, weak machine] notice in
            guard let self, let machine else { return }
            self.announce(notice, from: machine)
        }
        machine.onNoticesSeen = { [weak self, weak machine] ids in
            guard let self, let machine else { return }
            self.notices.removeAll { $0.machine == machine.id && ids.contains($0.notice.id) }
            self.plan { $0.noticesSeen(ids, machine: machine.id) }
        }
    }

    /// Remembers when a machine last answered, for as long as it does not.
    private func noteAnswer(of machine: HubSession) {
        if machine.state == .connected {
            answering.insert(machine.id)
        } else if answering.remove(machine.id) != nil {
            answeredAt[machine.id] = Date()
            saveRecords()
        }
    }

    /// The machine does not answer, whether it is being tried right now or not.
    func isSilent(_ machine: HubSession) -> Bool {
        if case .retrying = machine.state { true } else { false }
    }

    // MARK: - Devices

    /// What may reach the machines this app controls, one list for all of
    /// them, without the app itself.
    var pairedDevices: [PairedDevice] {
        PairedDevice.merging(
            machines.compactMap { machine in
                guard let devices = machine.devices else { return nil }
                return (
                    DeviceMachine(id: machine.id, name: machine.name),
                    devices.filter { !$0.this }.map(ListedDevice.init)
                )
            })
    }

    func refreshDevices() async {
        for machine in machines { await machine.refreshDevices() }
    }

    /// Removes the device from each of `machines`.
    func revoke(_ revocation: Revocation) {
        eachMachine(revocation.machines) { try await $0.revoke(device: revocation.device.name) }
    }

    func rename(_ device: PairedDevice, to name: String) {
        eachMachine(device.machines) { try await $0.rename(device: device.name, to: name) }
    }

    private func eachMachine(
        _ machines: [DeviceMachine], _ change: @escaping (HubSession) async throws -> Void
    ) {
        Task {
            for machine in machines {
                guard let session = self.machine(id: machine.id) else { continue }
                await report { try await change(session) }
            }
            // Whether there is a phone among them is the desk's to know.
            desk.machinesChanged()
        }
    }

    // MARK: - This Mac

    /// The connection to the hub on this Mac.
    var localConnection: HubSession? {
        machines.first(where: \.isLocal) ?? localMachine.flatMap(machine(id:))
    }

    /// Sets up the hub on this Mac, or takes the one that runs here, and
    /// has the app join it.
    func setUpThisMac() {
        changeHub {
            try await self.localHub.setUp()
            if self.localConnection?.isLocal != true { try await self.joinLocalHub() }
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

    /// Has the hub on this Mac use another relay, or none. Its devices hear
    /// of the change and follow.
    func setHubRelay(_ choice: LocalHub.Relay.Choice, token: String = "") {
        changeHub { try await self.localHub.setRelay(choice, token: token) }
    }

    /// Removes the hub the app set up, and this Mac from the machines. The
    /// terminals outlive a hub, so its sessions are ended first if the user
    /// said so.
    func uninstallHub(endingSessions: Bool) {
        changeHub {
            if endingSessions { try await self.localHub.endSessions() }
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

    /// Connects to a machine once more that does not know this Mac any more:
    /// to the hub here by itself; for any other the user picks the way.
    func connectAgain(_ machine: HubSession) {
        if isThisMac(machine), localHub.canPair {
            Task { await report { try await self.joinLocalHub() } }
        } else {
            settings = nil
            desk.run("machine.add")
        }
    }

    /// The hub here changed under the app: it listens elsewhere, or the
    /// keychain lost the login. Nobody has to say yes to that.
    private func joinAgainIfNeeded() async {
        guard localHub.canPair, let machine = localConnection else { return }
        switch machine.state {
        case .loginOutdated, .loginMissing: try? await joinLocalHub()
        default: break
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

    /// Has the hub on this Mac let the app in. Its own program makes the
    /// login, which goes into the keychain; nobody sees it.
    private func joinLocalHub() async throws {
        let login = try await localHub.join()
        let machine = try connect(login: login, known: localConnection)
        localMachine = machine.id
        machine.setVisible(visibleNearby)
    }

    // MARK: - Sessions

    /// How many sessions wait for the user, across all machines.
    var waiting: Int {
        machines.reduce(0) { count, machine in
            count + machine.sessions.filter { $0.status == .blocked }.count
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

    /// The sessions the user has in front of them, if the app is in front.
    private var inFront: Set<NotificationTarget> {
        guard windowOpen, settings == nil, NSApp.isActive, NSApp.keyWindow != nil else {
            return []
        }
        return Set(
            desk.sessionsOnShow.map { .session(machine: $0.machine, session: $0.session) })
    }

    /// What was notified about what is now in front goes, and a session that
    /// finished is seen.
    func frontChanged() {
        plan()
        for case .session(let id, let session) in inFront {
            guard let machine = machine(id: id) else { continue }
            machine.seen(session: session)
            for shown in notices where shown.machine == id && shown.notice.session == session {
                dismiss(shown)
            }
        }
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
            case .post(let note): notifier.post(note, sound: sound(for: note))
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
            guard let question = try? await machine.question(session: session) else { return }
            asked[SessionRef(machine: id, session: session)] = question
            let choices = question.choices.enumerated().map { "\($0 + 1)  \($1.label)" }
            let asks = [question.title, question.text, question.code].compactMap { $0 }
            let text = (asks + choices).joined(separator: "\n")
            plan { $0.question(text, session: session, machine: id) }
        }
    }

    private func snapshot(of machine: HubSession) -> MachineSnapshot {
        MachineSnapshot(id: machine.id, name: machine.name, control: machine.control)
    }

    private static func snapshot(of session: Session) -> SessionSnapshot {
        let status: SessionSnapshot.Status =
            switch session.status {
            case .blocked: .blocked
            case .done: .done
            case .working, .idle, .unknown: .other
            }
        return SessionSnapshot(
            id: session.id, agent: session.agent, name: session.name, title: session.title,
            status: status)
    }

    /// The file the user's configuration names for what happened, if any.
    private func sound(for note: PlannedNotification) -> URL? {
        let path =
            switch note.kind {
            case .waiting: desk.options.soundWaiting
            case .finished: desk.options.soundDone
            case .notices: nil as String?
            }
        return path.map { URL(fileURLWithPath: ($0 as NSString).expandingTildeInPath) }
    }

    /// Something an agent or a device wants the user to see now. It stays in
    /// the sidebar until it was seen.
    private func announce(_ notice: Notice, from machine: HubSession) {
        notices.insert(ShownNotice(machine: machine.id, notice: notice), at: 0)
        if notices.count > 20 { notices.removeLast(notices.count - 20) }
        let snapshot = NoticeSnapshot(
            id: notice.id, title: notice.title, body: notice.body, session: notice.session)
        let machineSnapshot = self.snapshot(of: machine)
        plan { $0.notice(snapshot, on: machineSnapshot) }
        frontChanged()
    }

    /// The notice was seen here; every other device forgets it too.
    func dismiss(_ shown: ShownNotice) {
        notices.removeAll { $0.id == shown.id }
        machine(id: shown.machine)?.seenNotice(shown.notice.id)
    }

    func dismissNotices() { notices.forEach(dismiss) }

    /// Shows what a notice is about.
    func open(_ shown: ShownNotice) {
        dismiss(shown)
        if let session = shown.notice.session {
            settings = nil
            desk.open(SessionRef(machine: shown.machine, session: session))
        }
    }

    private func respond(
        to id: String, about target: NotificationTarget?, with response: UserNotifier.Response
    ) {
        switch response {
        case .open:
            plan { $0.opened(id) }
            open(target)
        case .answer(let key):
            guard case .session(let machine, let session) = target else { return }
            answer(key, to: session, on: machine)
        }
    }

    /// Answers a waiting session from its notification, without the app
    /// coming forward; if the answer does not arrive, the notification
    /// says why. A question the app has not read is shown, never answered.
    private func answer(_ key: String, to session: String, on id: UUID) {
        guard let machine = machine(id: id) else { return }
        guard let question = asked[SessionRef(machine: id, session: session)],
            let keys = Self.keys(answering: question, with: key)
        else { return open(.session(machine: id, session: session)) }
        Task {
            do {
                let answered = try await machine.answer(
                    session: session, seen: question.seen, keys: keys)
                guard case .changed = answered else { return }
                plan {
                    $0.unanswered(
                        session: session, machine: id,
                        problem: L10n.now.t(
                            "It asks something else now", "現在は別の質問が表示されています"))
                }
            } catch {
                plan { $0.unanswered(session: session, machine: id, problem: error.userMessage) }
            }
        }
    }

    /// What choosing number `key` presses; `nil` when it cannot be chosen from
    /// afar: there is no such choice, or it takes words, written in the app.
    static func keys(answering question: Question, with key: String) -> [String]? {
        guard let index = Int(key), question.choices.indices ~= index - 1,
            !question.choices[index - 1].writes
        else { return nil }
        return question.choices[index - 1].keys
    }

    /// Brings up what a clicked notification is about.
    private func open(_ target: NotificationTarget?) {
        if case .session(let machine, let session) = target {
            settings = nil
            desk.open(SessionRef(machine: machine, session: session))
        }
        NSApp.activate()
        MiniphantApp.showWindow()
    }

    private func updateBadge() {
        let count = waiting
        NSApplication.shared.dockTile.badgeLabel = count > 0 ? String(count) : nil
    }

    // MARK: - Persistence

    /// What is remembered about a machine outside the keychain. The login
    /// itself is never written here.
    private struct MachineRecord: Codable {
        let id: UUID
        var name: String?
        /// What it last called itself.
        var hubName: String?
        /// Where `ssh` finds it, when it is reached that way.
        var host: String?
        /// When it last answered.
        var answeredAt: Date?
    }

    private enum DefaultsKey {
        static let machines = "machines"
        static let localMachine = "localMachine"
        static let visibleNearby = "visibleNearby"
        /// The kinds of notification switched off on this device.
        static let notificationsOff = "notificationsOff"
        /// Whether the sidebar shows the engines' usage windows.
        static let showsUsage = "showsUsage"
    }

    private func loadRecords() -> [MachineRecord] {
        guard let data = defaults.data(forKey: DefaultsKey.machines) else { return [] }
        return (try? JSONDecoder().decode([MachineRecord].self, from: data)) ?? []
    }

    private func saveRecords() {
        let records = machines.map {
            MachineRecord(
                id: $0.id, name: $0.customName, hubName: $0.hubName, host: hosts[$0.id],
                answeredAt: $0.state == .connected ? Date() : answeredAt[$0.id])
        }
        defaults.set(try? JSONEncoder().encode(records), forKey: DefaultsKey.machines)
        keptNames = machines.reduce(into: [:]) { $0[$1.id] = $1.hubName }
    }
}

extension ListedDevice {
    init(_ device: DeviceInfo) {
        self.init(
            name: device.name, kind: Kind(device.kind), control: device.control,
            lastSeen: device.lastSeen.map { Date(timeIntervalSince1970: TimeInterval($0)) },
            connected: device.connected)
    }
}

extension ListedDevice.Kind {
    init(_ kind: DeviceKind) {
        self =
            switch kind {
            case .phone: .phone
            case .tablet: .tablet
            case .computer: .computer
            }
    }

    var icon: Glyph {
        switch self {
        case .phone: .smartphone
        case .tablet: .tablet
        case .computer: .laptop
        }
    }
}
