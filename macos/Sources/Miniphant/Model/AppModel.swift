import AppKit
import ConnectionRules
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

    /// The pages of the settings, by the names the desk has for them.
    enum SettingsPage: String, CaseIterable, Identifiable {
        case general, agents, appearance, keys, notifications, devices, permissions, about

        var id: String { rawValue }
    }

    /// What a page of the settings leads to.
    enum SettingsDetail: Equatable {
        /// What another terminal has.
        case importing
        /// How this Mac is reached from afar.
        case reach
        /// A device, by its id in `devices`.
        case device(String)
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

    /// Whether the sidebar shows what is left of the accounts' limits and what
    /// is paid by key.
    var showsUsage: Bool {
        didSet { defaults.set(showsUsage, forKey: DefaultsKey.showsUsage) }
    }
    /// The settings page on show; `nil` while the settings are closed.
    var settings: SettingsPage? {
        didSet {
            if let settings { lastSettingsPage = settings }
            if oldValue != settings {
                settingsDetail = nil
                settingsRows.reset()
                if settings == nil || oldValue == nil { settingsInPage = false }
                if settings == nil { desk.leaveImport() }
            }
            frontChanged()
            desk.placeKeyboard()
        }
    }
    /// The page the settings were last on, where they open again.
    private(set) var lastSettingsPage = SettingsPage.general
    private(set) var settingsDetail: SettingsDetail?
    /// The rows of the page have the keyboard, and not the list of the pages.
    var settingsInPage = false
    @ObservationIgnored private(set) lazy var settingsRows = RowPage { [unowned self] in
        SettingsRows(self).sections
    }
    /// The page of the first start stands in place of the windows.
    var welcoming = false {
        didSet { if oldValue != welcoming { welcomeRows.reset(to: "hub") } }
    }
    @ObservationIgnored private(set) lazy var welcomeRows = RowPage { [unowned self] in
        WelcomeRows(self).sections
    }
    /// What sessions can be started with, and what sets that up.
    let agents = Agents()

    /// Opens what a page of the settings leads to, or with `nil` goes back.
    func showSettings(_ page: SettingsPage = .devices, detail: SettingsDetail?) {
        let from = settingsDetail
        if settings != page { settings = page }
        settingsDetail = detail
        switch from {
        case .reach? where detail == nil: settingsRows.reset(to: SettingsRows.reach)
        case .device(let id)? where detail == nil: settingsRows.reset(to: id)
        // Mostly all of it is wanted, and Enter is enough.
        case _ where detail == .importing: settingsRows.reset(to: SettingsRows.takeImport)
        default: settingsRows.reset()
        }
        settingsInPage = true
    }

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
    /// Whether this Mac looks for the computers on the same network, and may be
    /// found by them while the app is open. macOS asks the user about the local
    /// network the first time.
    var findsNearby: Bool {
        didSet {
            defaults.set(findsNearby, forKey: DefaultsKey.findsNearby)
            localConnection?.setVisible(findsNearby)
        }
    }
    /// A newer Miniphant on this Mac, until the user said which one to use.
    var newer: NewerMiniphant?
    /// True while the hub's uninstallation waits for confirmation.
    var uninstallingHub = false
    /// The device whose removal waits for confirmation.
    var removing: KnownDevice?
    /// A machine that a device is no longer to use, once that is confirmed.
    var revoking: Revocation?
    /// What is to end on all of the user's devices, once that is confirmed.
    var ending: Ending?
    /// What has its rename sheet showing.
    var renaming: Renaming?

    struct Revocation: Identifiable {
        let device: KnownDevice
        let use: KnownDevice.Use
        var id: String { device.id }
    }

    struct Ending: Identifiable {
        let act: DeskCircleAct
        let asks: DeskCircleConfirm
        let id = UUID()
    }

    enum Renaming: Identifiable {
        case device(KnownDevice)
        /// This very Mac's hub.
        case machine(HubSession)

        var id: String {
            switch self {
            case .device(let device): device.id
            case .machine(let machine): machine.id.uuidString
            }
        }
    }

    /// Machines whose sessions the user does not want to see here: their logins
    /// are kept, and nothing connects to them.
    private(set) var resting: [RestingMachine] = []

    struct RestingMachine: Identifiable {
        let id: UUID
        var customName: String?
        var hubName: String?
        /// Which machine it is, by its login.
        let machineId: String?
        var name: String { customName ?? hubName ?? "Machine" }
    }

    /// A hub's refusal or failure, in a sentence.
    struct Failure: Identifiable {
        let message: String
        let id = UUID()
    }
    /// Whether any of the main window can be seen: it is not closed, hidden,
    /// minimized or covered. What only keeps it up to date rests until it is.
    var windowShown = true {
        didSet { if oldValue != windowShown { frontChanged() } }
    }
    /// The time as the window tells it, by the minute.
    private(set) var now = Date()
    /// When the machines are asked for the usage in the sidebar.
    @ObservationIgnored let usage = UsageRounds()
    /// The kinds of notification switched on, on this device.
    private(set) var notified = Set(NotificationKind.allCases)
    /// Whether the user let the app notify them, as last looked at; `nil`
    /// before that, and outside an app bundle.
    private(set) var notificationPermission: NotificationPermission?
    /// The user did not turn notifications off in the app itself.
    private var wantsNotifications: Bool {
        didSet { defaults.set(wantsNotifications, forKey: DefaultsKey.wantsNotifications) }
    }

    enum NotificationPermission {
        case notAsked, allowed, denied
    }

    @ObservationIgnored private let secrets: SecretStore
    /// This Mac's own end of the way to other machines, one for the app.
    @ObservationIgnored let device: Device
    /// The user's devices, which know each other. `nil` only when what is kept
    /// of them, or this Mac's key, cannot be read.
    @ObservationIgnored private(set) var circle: Circle?
    /// Those apart from this Mac, also the ones that are away.
    private(set) var ownDevices: [CircleDevice] = []
    /// The machines all of them have, by their ids.
    private(set) var sharedMachines: Set<String> = []
    /// The same with the key earlier versions kept in the Keychain, for the
    /// logins that were brought over from there.
    @ObservationIgnored private var earlierDevice: (key: Data, device: Device)?
    /// The machine this Mac is itself, as its devices were told last.
    @ObservationIgnored private var ownMachine: String?
    /// The machines whose login is being brought over.
    private(set) var bringingOver: Set<UUID> = []
    /// The Keychain has none for these.
    private(set) var notInKeychain: Set<UUID> = []
    /// Why the key machines know this Mac by, or what it knows of the user's
    /// devices, could not be read. No machine is added meanwhile: its login
    /// would be worth nothing the next time.
    @ObservationIgnored private var keyFailure: (any Error)?
    /// The hosts of the machines that are reached through `ssh`.
    @ObservationIgnored private var hosts: [UUID: String] = [:]
    /// When each machine that does not answer last did.
    private(set) var answeredAt: [UUID: Date] = [:]
    @ObservationIgnored private var answering: Set<UUID> = []
    /// What macOS says about the local network.
    @ObservationIgnored let localNetwork: LocalNetworkPermission
    /// The machines macOS keeps the app from.
    @ObservationIgnored let kept: KeptBack
    /// Whether macOS lets the app look for machines nearby.
    var nearbyAccess = LocalNetworkAccess.free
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

    /// Makes the one `Circle`, as its own initializer does.
    typealias MakeCircle = (Device, OwnDevice, String?, [String], any CircleSink) -> Circle

    init(
        localNetwork: LocalNetworkPermission = .system, secrets: SecretStore = .own,
        circle make: MakeCircle = Circle.init(device:own:saved:machineIds:sink:)
    ) {
        self.localNetwork = localNetwork
        self.secrets = secrets
        kept = KeptBack(localNetwork)
        language = AppLanguage.stored
        showsUsage = defaults.object(forKey: DefaultsKey.showsUsage) as? Bool ?? true
        findsNearby = defaults.bool(forKey: DefaultsKey.findsNearby)
        wantsNotifications =
            defaults.object(forKey: DefaultsKey.wantsNotifications) as? Bool ?? true
        do {
            device = try Device(key: secrets.deviceKey(orMake: generateDeviceKey))
        } catch {
            keyFailure = error
            device = try! Device(key: generateDeviceKey())
        }
        let records = loadRecords()
        localMachine = defaults.string(forKey: DefaultsKey.localMachine).flatMap(UUID.init)
        readCircle(having: records.map(\.id), make)
        for record in records {
            hosts[record.id] = record.host
            answeredAt[record.id] = record.answeredAt
            if record.rests == true {
                let login = secrets.access(to: record.id)?.login
                resting.append(
                    RestingMachine(
                        id: record.id, customName: record.name, hubName: record.hubName,
                        machineId: login.flatMap(storedMachineId)))
            } else {
                machines.append(session(record.id, named: record.name, hub: record.hubName))
            }
        }
        welcoming = machines.isEmpty && resting.isEmpty
        machines.forEach(observe)
        localConnection?.setVisible(findsNearby)
        tellOwnMachine()
        let off = Set(defaults.stringArray(forKey: DefaultsKey.notificationsOff) ?? [])
        notified = Set(NotificationKind.allCases.filter { !off.contains($0.rawValue) })
        planner = NotificationPlanner(
            enabled: notified, words: language.resolved == .ja ? .japanese : .english)
        notifier.onRespond = { [weak self] id, target, response in
            self?.respond(to: id, about: target, with: response)
        }
        notifier.isInFront = { [weak self] target in self?.inFront.contains(target) ?? false }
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
                MainActor.assumeIsolated {
                    // Those that answer now did so until now.
                    self?.saveRecords()
                    self?.desk.saveNow()
                }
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
        await refreshNotificationPermission()
        // The user turned them on, and macOS knows nothing of it under this app's name.
        if notificationPermission == .notAsked,
            defaults.object(forKey: DefaultsKey.wantsNotifications) as? Bool == true
        {
            setNotifies(true)
        }
        newer = await localHub.launch()
        // An update replaces the hub, and the connection may have met the one
        // before, for which it waits long.
        localConnection?.reconnect()
        await joinAgainIfNeeded()
        await updates.checkIfDue()
    }

    /// Has `now` go on with every minute while the window can be seen.
    func keepTime() async {
        while windowShown, !Task.isCancelled {
            now = Date()
            let into = now.timeIntervalSinceReferenceDate.truncatingRemainder(dividingBy: 60)
            try? await Task.sleep(for: .seconds(60 - into))
        }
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
        let access = secrets.access(to: id)
        let login = access?.login
        let device = access.flatMap(owner) ?? device
        return if let host = hosts[id] {
            HubSession(
                id: id, customName: name, hubName: hub, login: login, host: host, device: device,
                delegate: MacSession(secrets: secrets, circle: circle))
        } else {
            HubSession(
                id: id, customName: name, hubName: hub, login: login, device: device,
                delegate: MacSession(secrets: secrets, circle: circle))
        }
    }

    /// The device a login belongs to.
    private func owner(of access: SecretStore.Access) -> Device? {
        guard let key = access.key else { return device }
        if let earlierDevice, earlierDevice.key == key { return earlierDevice.device }
        guard let device = try? Device(key: key) else { return nil }
        device.setMachine(id: ownMachine)
        earlierDevice = (key, device)
        return device
    }

    /// The hub on this Mac runs behind it, not elsewhere.
    func isThisMac(_ machine: HubSession) -> Bool {
        machine.isLocal || machine.id == localMachine
    }

    /// The host of the user's SSH configuration a machine is reached at.
    func host(of machine: HubSession) -> String? { hosts[machine.id] }

    /// Connects to the machine a login leads to; through `ssh`, when it is
    /// one of a `host`. The login is kept before anything
    /// connects, so a machine never exists without it. One the app has
    /// already, also as `known`, keeps its name and takes the new login. A new
    /// one that is `called` like another gets a number behind its name.
    @discardableResult
    func connect(
        login: String, host: String? = nil, known: HubSession? = nil, called: String? = nil
    ) throws -> HubSession {
        // Says so when it is no login at all.
        _ = try loginMachineId(login: login)
        if known == nil { wake(machineOf: login) }
        let known = known ?? machine(of: login)
        // The hub beside the app is reached best as it is.
        if let known, known.isLocal, !loginIsLocal(login: login) { return known }
        let id = known?.id ?? UUID()
        try secrets.save(.init(login: login), for: id)
        hosts[id] = host
        if let known {
            if let host {
                try known.connect(login: login, host: host)
            } else {
                try known.connect(login: login, device: device)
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
        return machine
    }

    /// Whether the login of a machine may still be where earlier versions
    /// kept it.
    func mayBringOver(_ machine: HubSession) -> Bool {
        machine.state == .loginMissing && !isThisMac(machine)
            && !notInKeychain.contains(machine.id)
    }

    /// Takes the login of a machine out of the Keychain, for which macOS may
    /// ask the user: nothing else in the app reads it.
    func bringOver(_ machine: HubSession) {
        let id = machine.id
        guard bringingOver.insert(id).inserted else { return }
        Task {
            defer { bringingOver.remove(id) }
            await report {
                do {
                    let login = try await EarlierKeychain.login(of: id)
                    var access = SecretStore.Access(login: login)
                    // `ssh` leads there whatever key this Mac has.
                    if self.hosts[id] == nil {
                        let brought = self.machines.lazy
                            .compactMap { self.secrets.access(to: $0.id)?.key }.first
                        access.key =
                            if let brought { brought } else {
                                try await EarlierKeychain.deviceKey()
                            }
                    }
                    // Connected to anew, or removed, while macOS asked.
                    guard machine.state == .loginMissing, self.machine(id: id) != nil else {
                        return
                    }
                    try self.secrets.save(access, for: id)
                    if let host = self.hosts[id] {
                        try machine.connect(login: login, host: host)
                    } else if let owner = self.owner(of: access) {
                        try machine.connect(login: login, device: owner)
                    }
                    self.desk.machinesChanged()
                } catch let failure as EarlierKeychain.Failure where failure.isMissing {
                    self.notInKeychain.insert(id)
                    throw failure
                }
            }
        }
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

    /// This Mac's hub says it to the others, so that both are one device there.
    private func tellOwnMachine() {
        let own = localConnection?.machineId
        guard own != ownMachine else { return }
        ownMachine = own
        device.setMachine(id: own)
        earlierDevice?.device.setMachine(id: own)
        circle?.setOwn(own: ownDevice)
    }

    func rename(_ machine: HubSession, to name: String) {
        let name = name.trimmingCharacters(in: .whitespacesAndNewlines)
        machine.customName = name.isEmpty ? nil : name
        saveRecords()
        desk.machinesChanged()
    }

    /// Forgets a machine here, as the user said. What it knows of this Mac
    /// stays there, and the user's other devices keep it.
    func forget(_ id: UUID) {
        let known = machine(id: id)?.machineId ?? resting.first { $0.id == id }?.machineId
        if let known { circle?.forgetMachine(machineId: known) }
        drop(id)
    }

    /// Lets go of a machine and its login.
    private func drop(_ id: UUID) {
        secrets.remove(id)
        hosts[id] = nil
        answeredAt[id] = nil
        if let machine = machine(id: id) {
            takeOut(machine)
        } else {
            resting.removeAll { $0.id == id }
            saveRecords()
        }
        if localMachine == id { localMachine = nil }
        PageWeb.forget(machine: id)
    }

    /// Whether the sessions of a machine show here.
    func setShows(_ id: UUID, _ on: Bool) {
        if on {
            guard let at = resting.firstIndex(where: { $0.id == id }) else { return }
            let known = resting.remove(at: at)
            let machine = session(id, named: known.customName, hub: known.hubName)
            observe(machine)
            machines.append(machine)
            saveRecords()
            desk.machinesChanged()
        } else if let machine = machine(id: id) {
            resting.append(
                RestingMachine(
                    id: id, customName: machine.customName, hubName: machine.hubName,
                    machineId: machine.machineId))
            takeOut(machine)
        }
    }

    /// Joining a machine anew that rests here takes its place, not another.
    private func wake(machineOf login: String) {
        guard let identity = try? loginMachineId(login: login),
            let known = resting.first(where: { $0.machineId == identity })
        else { return }
        setShows(known.id, true)
    }

    private func takeOut(_ machine: HubSession) {
        machine.disconnect()
        plan { $0.machineGone(machine.id) }
        machines.removeAll { $0.id == machine.id }
        answering.remove(machine.id)
        kept.forget(machine.id)
        saveRecords()
        notices.removeAll { $0.machine == machine.id }
        agents.forget(machine.id)
        desk.machineReset(machine.id)
        desk.machinesChanged()
        updateBadge()
    }

    private func observe(_ machine: HubSession) {
        machine.onChange = { [weak self, weak machine] in
            guard let self else { return }
            if let machine {
                self.noteAnswer(of: machine)
                self.noteWay(to: machine)
                self.agents.sessionsChanged(on: machine)
            }
            self.tellOwnMachine()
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
            self.asked = Self.stillAsked(self.asked, on: machine.id, by: sessions)
            let snapshot = self.snapshot(of: machine)
            self.plan { $0.sessions(sessions.map(Self.snapshot(of:)), on: snapshot) }
            // An agent went to work, say.
            if self.settings == .devices, self.windowShown, self.isThisMac(machine) {
                Task { await machine.refreshAwake() }
            }
        }
        machine.onPrompts = { [weak self, id = machine.id] session, prompts in
            self?.desk.prompts(prompts, to: SessionRef(machine: id, session: session))
        }
        machine.said = { [weak self, id = machine.id] session, text in
            self?.desk.numbered(text, in: SessionRef(machine: id, session: session)) ?? text
        }
        machine.onReturned = { [weak self, id = machine.id] session, prompts, why in
            self?.desk.returned(prompts, to: SessionRef(machine: id, session: session), why: why)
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

    /// The machine does not answer, whether it is being tried right now or not,
    /// and nothing on this Mac is why.
    func isSilent(_ machine: HubSession) -> Bool {
        if case .retrying = machine.state { kept[machine.id] == nil } else { false }
    }

    /// Asks macOS whether it is why a machine is not reached.
    private func noteWay(to machine: HubSession) {
        switch machine.state {
        case .retrying:
            kept.missed(machine.id) { [weak self, id = machine.id] in
                await self?.places(of: id) ?? []
            } again: { [weak machine] in
                machine?.reconnect()
            }
        case .connecting: break
        default: kept.forget(machine.id)
        }
    }

    /// Where this Mac connects to on the way to a machine.
    private func places(of id: UUID) async -> [String] {
        if let host = hosts[id] { return await places(ofHost: host) }
        return secrets.access(to: id).map { linkAddresses(link: $0.login) } ?? []
    }

    func places(ofHost host: String) async -> [String] {
        await sshFirstHop(host: host).map { [$0] } ?? []
    }

    /// Whether macOS lets the app through to a machine that was not reached.
    func access(to machine: HubSession) async -> LocalNetworkAccess {
        await localNetwork.now(places(of: machine.id))
    }

    // MARK: - Devices

    /// The user's computers and phones apart from this Mac, one entry each
    /// however they are connected with it.
    var devices: [KnownDevice] {
        let own = machines.map { machine in
            DeviceMachine(
                id: machine.id, name: machine.name, identity: machine.machineId,
                isHere: isThisMac(machine))
        }
        let rest = resting.map {
            DeviceMachine(id: $0.id, name: $0.name, identity: $0.machineId)
        }
        return KnownDevice.all(
            machines: own + rest,
            reached: Set(machines.filter { $0.state == .connected }.map(\.id)),
            lists: zip(machines, own).compactMap { machine, listed in
                machine.devices.map {
                    (listed, $0.filter { !$0.this }.map(ListedDevice.init))
                }
            },
            members: ownDevices.map(MemberDevice.init), shared: sharedMachines)
    }

    /// The entry of a machine there.
    func device(of machine: HubSession) -> KnownDevice? {
        devices.first { $0.machine?.id == machine.id }
    }

    /// Whether the sessions of a device show here.
    func shows(_ device: KnownDevice) -> Bool {
        device.machine.flatMap { machine(id: $0.id) } != nil
    }

    func refreshDevices() async {
        for machine in machines { await machine.refreshDevices() }
    }

    /// Takes the use of one machine away from a device.
    func revoke(_ revocation: Revocation) {
        guard let machine = machine(id: revocation.use.machine.id) else { return }
        Task {
            await report { try await machine.revoke(device: revocation.use.name) }
            // Whether there is a phone among them is the desk's to know.
            desk.machinesChanged()
        }
    }

    /// Ends all there is between a device and this app: what it may use, and
    /// that its sessions show here, on its side as well. A machine the user's
    /// other devices have, and a device that is one of them, is only taken off
    /// this Mac.
    func remove(_ device: KnownDevice) {
        if settingsDetail == .device(device.id) { showSettings(detail: nil) }
        if device.staysWithOthers {
            if let own = device.machine { forget(own.id) }
            return
        }
        Task {
            for use in device.uses {
                guard let machine = machine(id: use.machine.id) else { continue }
                await report { try await machine.revoke(device: use.name) }
            }
            guard let own = device.machine else { return desk.machinesChanged() }
            var told = false
            if let machine = machine(id: own.id) {
                told = await leave(machine)
            }
            forget(own.id)
            guard !told else { return }
            desk.say(
                language.resolved.t(
                    "Removed here. Remove this Mac on \(device.name), too: Settings › Devices.",
                    "ここから削除しました。\(device.name)の「設定」›「デバイス」でも、このMacを削除してください。"))
        }
    }

    /// Has a machine forget this Mac. Whether it does.
    private func leave(_ machine: HubSession) async -> Bool {
        if machine.state == .rejected { return true }
        guard machine.state == .connected, machine.control,
            let own = machine.devices?.first(where: \.this)
        else { return false }
        do {
            try await machine.revoke(device: own.name)
            return true
        } catch HubError.Closed {
            // With the login its connection ends, sometimes before the answer.
            return true
        } catch {
            return false
        }
    }

    /// Gives a device another name, here and on every machine it may use.
    func rename(_ device: KnownDevice, to name: String) {
        if let id = device.machine?.id {
            if let machine = machine(id: id) {
                rename(machine, to: name)
            } else if let at = resting.firstIndex(where: { $0.id == id }) {
                resting[at].customName = name.isEmpty ? nil : name
                saveRecords()
            }
        }
        guard !name.isEmpty else { return }
        Task {
            for use in device.uses where use.name != name {
                guard let machine = machine(id: use.machine.id) else { continue }
                await report { try await machine.rename(device: use.name, to: name) }
            }
        }
    }

    // MARK: - The user's devices

    /// Reads what the user's devices know of each other, before anything
    /// connects. `known` are the machines there is a login for.
    private func readCircle(having known: [UUID], _ make: MakeCircle) {
        guard keyFailure == nil else { return }
        let logins = known.compactMap { id in
            secrets.access(to: id).map { (id: id, login: $0.login) }
        }
        ownMachine = logins.first { $0.id == localMachine || loginIsLocal(login: $0.login) }
            .flatMap { storedMachineId(login: $0.login) }
        device.setMachine(id: ownMachine)
        do {
            let saved = try secrets.circle()
            let events = CircleEvents(secrets) { [weak self] in self?.hear($0) }
            circle = make(
                device, ownDevice, saved, logins.compactMap { storedMachineId(login: $0.login) },
                events)
            readOwnDevices()
        } catch {
            keyFailure = error
        }
    }

    /// This Mac as the others are to see it.
    private var ownDevice: OwnDevice {
        OwnDevice(name: HubInstall.thisMac, kind: .computer, machine: ownMachine)
    }

    private func readOwnDevices() {
        ownDevices = circle?.devices().filter { !$0.this } ?? []
        sharedMachines = Set(circle?.machines().map(\.machineId) ?? [])
    }

    private func hear(_ event: CircleEvents.Event) {
        switch event {
        case .changed:
            readOwnDevices()
            tellCircle()
            leavePageOfGone()
        case .came(let enrolled, let by):
            let isNew = machine(of: enrolled.login) == nil
            do {
                let machine = try connect(login: enrolled.login, called: enrolled.machine)
                if isNew { desk.came(machine.name, by: by) }
            } catch {
                desk.say(error.told, error: true)
            }
        case .gone(let ids):
            let gone =
                machines.map { ($0.id, $0.name, $0.machineId) }
                + resting.map { ($0.id, $0.name, $0.machineId) }
            let dropped = gone.filter { $0.2.map(ids.contains) ?? false }
            for (id, _, _) in dropped { drop(id) }
            leavePageOfGone()
            desk.gone(dropped.map(\.1))
        case .removed(let by): desk.removed(by: by)
        case .shutOut(let machineId, let by): desk.shutOut(machineId, by: by)
        case .asksToJoin(let join): desk.asksToJoin(join)
        case .unsaved(let error): desk.say(error.told, error: true)
        }
    }

    private func leavePageOfGone() {
        guard case .device(let id)? = settingsDetail else { return }
        if !devices.contains(where: { $0.id == id }) { showSettings(detail: nil) }
    }

    /// Tells the desk what the user's devices are now, and what this Mac can
    /// give them.
    func tellCircle() {
        guard let circle else { return }
        desk.setCircle(circle, having: machines.compactMap(\.machineId))
    }

    /// Does something to a device or a machine for all of the user's devices;
    /// what ends something is asked first.
    func act(_ act: DeskCircleAct) {
        guard let circle else { return }
        if let asks = desk.confirm(act, in: circle) {
            ending = Ending(act: act, asks: asks)
        } else {
            carryOut(act)
        }
    }

    /// `keep`: the devices that stay though the one that goes let them in.
    /// `itsMachine`: the machine it runs on goes as well.
    func carryOut(_ act: DeskCircleAct, keep: [String] = [], itsMachine: Bool = false) {
        guard let circle else { return }
        switch act {
        case .share(let machineId): return share(machineId)
        case .removeMachine(let machineId): circle.removeMachine(machineId: machineId)
        case .removeDevice(let id):
            do {
                try circle.removeDevice(deviceId: id, keep: keep, itsMachine: itsMachine)
            } catch {
                return desk.say(error.told, error: true)
            }
        case .leave: Task { await circle.leave() }
        }
        if case .device? = settingsDetail { showSettings(detail: nil) }
    }

    /// Gives a machine to the user's other devices.
    func share(_ machineId: String) {
        guard let circle else { return }
        orSay { try await circle.share(machineId: machineId) }
    }

    /// Has the hub on this Mac trust the user's devices anew.
    func startOver() {
        guard let circle, let machine = localConnection else { return }
        orSay { try await machine.startOver(with: circle) }
    }

    /// Why it did not work is said in the status line.
    private func orSay(_ work: @escaping () async throws -> Void) {
        Task {
            do { try await work() } catch { desk.say(error.told, error: true) }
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

    /// Opens the newer Miniphant and quits this one or, where only its hub is
    /// there, opens the page to get it from.
    func open(_ newer: NewerMiniphant) {
        guard let app = newer.app else {
            NSWorkspace.shared.open(Updates.repository.appending(path: "releases"))
            return
        }
        let how = NSWorkspace.OpenConfiguration()
        // One that runs already comes to the front. Else macOS would bring this one
        // there, which has the same identifier.
        how.createsNewApplicationInstance = !NSRunningApplication.runningApplications(
            withBundleIdentifier: HubInstall.appID
        ).contains { $0.bundleURL?.standardizedFileURL == app.standardizedFileURL }
        Task {
            do {
                _ = try await NSWorkspace.shared.openApplication(at: app, configuration: how)
                NSApp.terminate(nil)
            } catch {
                failure = Failure(message: error.told)
            }
        }
    }

    func setHubStartsAtLogin(_ atLogin: Bool) {
        changeHub { try await self.localHub.setStartsAtLogin(atLogin) }
    }

    /// Removes the hub the app set up, and this Mac from the machines. The
    /// terminals outlive a hub, so its sessions are ended first if the user
    /// said so.
    func uninstallHub(endingSessions: Bool) {
        changeHub {
            if endingSessions { try await self.localHub.endSessions() }
            try await self.localHub.uninstall()
            if let machine = self.localMachine { self.forget(machine) }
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
    /// login is gone. Nobody has to say yes to that.
    private func joinAgainIfNeeded() async {
        // Joining would start one the user has stopped.
        guard localHub.canPair, localHub.state != .stopped, let machine = localConnection
        else { return }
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
            await joinAgainIfNeeded()
        }
    }

    /// Has the hub on this Mac let the app in. Its own program makes the
    /// login; nobody sees it.
    private func joinLocalHub() async throws {
        let login = try await localHub.join()
        let machine = try connect(login: login, known: localConnection)
        localMachine = machine.id
        machine.setVisible(findsNearby)
        tellOwnMachine()
    }

    // MARK: - Sessions

    /// How many sessions wait for the user, across all machines.
    var waiting: Int {
        machines.reduce(0) { count, machine in
            count + machine.sessions.filter { $0.status == .blocked }.count
        }
    }

    /// Runs a hub command; a refusal or failure is shown. Returns whether the
    /// command went through.
    @discardableResult
    private func report(_ command: () async throws -> Void) async -> Bool {
        do {
            try await command()
            return true
        } catch {
            failure = Failure(message: error.told)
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

    /// Whether the app notifies the user: macOS lets it, and the user did not
    /// turn it off here.
    var notifies: Bool { wantsNotifications && notificationPermission == .allowed }

    /// Turning them on is what has macOS ask the user, the first time.
    func setNotifies(_ on: Bool) {
        wantsNotifications = on
        guard on else { return }
        Task {
            await refreshNotificationPermission()
            switch notificationPermission {
            case .notAsked:
                await notifier.requestAuthorization()
                await refreshNotificationPermission()
            case .denied: NSWorkspace.shared.open(UserNotifier.systemSettings)
            case .allowed, nil: break
            }
        }
    }

    /// The sessions the user has in front of them, if the app is in front.
    private var inFront: Set<NotificationTarget> {
        guard windowShown, settings == nil, NSApp.isActive, NSApp.keyWindow != nil else {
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
            for shown in notices
            where shown.machine == id && shown.notice.session == session && !shown.notice.stays {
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
            case .post(let note):
                notifier.post(note, shown: wantsNotifications, sound: sound(for: note))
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

    /// `asked` without what the sessions of a machine no longer wait for.
    static func stillAsked(
        _ asked: [SessionRef: Question], on machine: UUID, by sessions: [Session]
    ) -> [SessionRef: Question] {
        let waiting = Set(sessions.filter { $0.status == .blocked }.map(\.id))
        return asked.filter { $0.key.machine != machine || waiting.contains($0.key.session) }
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
            id: session.id, agent: session.agent, run: session.run, name: session.name,
            title: session.title, status: status)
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
            id: notice.id, title: notice.title, body: notice.body, session: notice.session,
            stays: notice.stays)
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
                plan { $0.unanswered(session: session, machine: id, problem: error.told) }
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

    /// What is remembered about a machine beside its login, which is never
    /// written here.
    private struct MachineRecord: Codable {
        let id: UUID
        var name: String?
        /// What it last called itself.
        var hubName: String?
        /// Where `ssh` finds it, when it is reached that way.
        var host: String?
        /// When it last answered.
        var answeredAt: Date?
        /// Its sessions do not show here.
        var rests: Bool?
    }

    private enum DefaultsKey {
        static let machines = "machines"
        static let localMachine = "localMachine"
        static let findsNearby = "findsNearby"
        /// Off when the user turned notifications off in the app.
        static let wantsNotifications = "notifications"
        /// The kinds of notification switched off on this device.
        static let notificationsOff = "notificationsOff"
        /// Whether the sidebar shows the usage.
        static let showsUsage = "showsUsage"
    }

    private func loadRecords() -> [MachineRecord] {
        guard let data = defaults.data(forKey: DefaultsKey.machines) else { return [] }
        return (try? JSONDecoder().decode([MachineRecord].self, from: data)) ?? []
    }

    private func saveRecords() {
        let records =
            machines.map {
                MachineRecord(
                    id: $0.id, name: $0.customName, hubName: $0.hubName, host: hosts[$0.id],
                    answeredAt: $0.state == .connected ? Date() : answeredAt[$0.id])
            }
            + resting.map {
                MachineRecord(
                    id: $0.id, name: $0.customName, hubName: $0.hubName, host: hosts[$0.id],
                    answeredAt: answeredAt[$0.id], rests: true)
            }
        defaults.set(try? JSONEncoder().encode(records), forKey: DefaultsKey.machines)
        keptNames = machines.reduce(into: [:]) { $0[$1.id] = $1.hubName }
    }
}

extension ListedDevice {
    init(_ device: DeviceInfo) {
        self.init(
            name: device.name, kind: Kind(device.kind), key: device.id, machine: device.machine,
            control: device.control,
            lastSeen: device.lastSeen.map { Date(timeIntervalSince1970: TimeInterval($0)) },
            connected: device.connected)
    }
}

extension MemberDevice {
    init(_ device: CircleDevice) {
        self.init(
            id: device.id, name: device.name, kind: .init(device.kind), key: device.infoId,
            machine: device.machine, letInBy: device.letInBy,
            since: device.since.map { Date(timeIntervalSince1970: TimeInterval($0)) })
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
