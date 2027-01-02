import ConnectionRules
import Foundation
import HubSession
import MphantFFI
import Network
import NotificationRules
import Observation
import SwiftUI
import UIKit
import UserNotifications
import WebKit

/// The machines, what the screens show, and the notifications about what the
/// machines report.
@MainActor
@Observable
final class AppModel {
    let preferences: Preferences
    let log = ConnectionLog()
    let keys = KeyRing()

    private(set) var machines: [HubSession] = []
    /// What is kept of each machine beside its secrets.
    private var records: [UUID: MachineRecord] = [:]

    /// Which list is shown when nothing is open over it.
    var page = HomePage.sessions {
        didSet { if page != oldValue { list = SessionList() } }
    }
    private(set) var list = SessionList()
    /// What was opened over the lists.
    var path: [Screen] = [] {
        didSet {
            closeSessions()
            if !path.contains(where: \.startsSession) { carried = nil }
            if let last = current { preferences.lastSession = last }
            peeks = false
            front = columns.inSight.last.map(Front.screen) ?? .list
            leavePage(after: oldValue)
        }
    }
    /// The size of the app's window.
    var window = CGSize.zero {
        didSet {
            if columns.isOne || columns.fitsList { peeks = false }
            seePage()
        }
    }
    /// The list is over what took its room.
    var peeks = false
    /// Where an attached keyboard's keys go.
    var front = Front.list
    /// What takes the keyboard as soon as it is there.
    var called: Front?
    /// True while the app is in front; set from the scene's phase.
    var active = true {
        didSet {
            plan()
            if !active { keepDrafts() }
        }
    }

    /// The one page that is open: on show, or left to write about it.
    var openPage: OpenPage?
    /// The session whose pages are listed, and whether a key asked for that.
    var choosesPage: (ref: SessionRef, byKey: Bool)?
    /// What the pages of each machine keep, apart from those of the others, as all of them
    /// are at `localhost`. It is gone with the app.
    @ObservationIgnored private var pageStores: [UUID: WKWebsiteDataStore] = [:]

    /// Grows whenever a machine's connection is made anew: terminals have to
    /// be attached again then.
    private(set) var renewals: [UUID: Int] = [:]
    /// How long each machine took to answer its last check, in milliseconds.
    var answeredIn: [UUID: Int] = [:]

    /// A link that was opened outside the app, until the user said yes or no.
    var invitation: String?
    /// The machines that came along with one just added, by that one.
    private(set) var arrivals: [UUID: [Arrival]] = [:]

    /// Those of them that came while *Connected* was not on screen, by the
    /// machine they came with, until the user has seen it said: none is added
    /// without a word.
    private(set) var unannounced: [UUID: [UUID]] = [:]

    /// The user's other devices, and the machines that come and go with them.
    @ObservationIgnored let devices: UserDevices

    /// This phone's own end of the way to every machine.
    @ObservationIgnored private let device: Device
    /// Why the key machines are to know it by could not be kept: nothing can
    /// be added then, since the next start would be a stranger to it.
    @ObservationIgnored private let keyFailure: (any Error)?
    @ObservationIgnored private let network = NWPathMonitor()
    /// Where this phone is.
    private(set) var place = Place.now(online: true)
    /// The machines that were reached over Tailscale.
    private(set) var proven: Set<UUID> = []
    /// What iOS says about the local network.
    @ObservationIgnored let localNetwork = LocalNetworkPermission.system
    /// The machines iOS keeps the app from.
    @ObservationIgnored let kept = KeptBack(.system)
    /// What iOS lets the app run on for behind another one.
    @ObservationIgnored private var leaving = UIBackgroundTaskIdentifier.invalid
    @ObservationIgnored private var asleep = false
    /// Another app is over this one.
    @ObservationIgnored private var isBehind = false

    @ObservationIgnored private let notifier = Notifier()
    @ObservationIgnored private var planner: NotificationPlanner
    /// The question each waiting session's notification shows.
    @ObservationIgnored private var asked: [SessionRef: Question] = [:]
    /// What is being written to each session.
    @ObservationIgnored private var drafts: [SessionRef: Draft] = [:]
    /// Where drafts are that came back from sessions that have ended, to which
    /// nothing leads any more.
    private(set) var stranded: [SessionRef] = []
    /// The one of them the next session that is started is for.
    @ObservationIgnored var carried: SessionRef?
    @ObservationIgnored private var readers: [SessionRef: QuestionReader] = [:]
    @ObservationIgnored private var opened: [SessionRef: OpenSession] = [:]
    /// The subagents whose conversations are followed.
    @ObservationIgnored private var followed: Set<Screen> = []
    /// The session an agent is installed or signed in to in, and whether its
    /// machine has listed it yet.
    @ObservationIgnored private var setUp: (ref: SessionRef, listed: Bool)?
    /// Two taps open one shell.
    @ObservationIgnored private var openingShells: Set<SessionRef> = []
    @ObservationIgnored private let defaults: UserDefaults

    private static let machinesKey = "machines"

    private struct MachineRecord: Codable {
        let id: UUID
        var name: String?
        /// What the machine called itself last, for while it is not there.
        var known: String?
        /// What tells the machine from every other, for when its login is
        /// gone, as on a phone set up from a backup.
        var machine: String?
        /// Switched off: not connected, and left out of the lists.
        var off: Bool?
        /// When it was last connected.
        var seen: Date?
        /// How its hub is reached, when that is over SSH.
        var ssh: SshAccess?
    }

    init(defaults: UserDefaults = .standard) {
        self.defaults = defaults
        speak(japanese: speaksJapanese)
        preferences = Preferences(defaults)
        planner = NotificationPlanner(
            enabled: preferences.notified, words: speaksJapanese ? .japanese : .english)
        let (device, circle, keyFailure) = Self.makeDevice()
        (self.device, self.keyFailure) = (device, keyFailure)
        drafts = preferences.drafts.mapValues { Draft($0) }
        let kept =
            defaults.data(forKey: Self.machinesKey)
            .flatMap { try? JSONDecoder().decode([MachineRecord].self, from: $0) } ?? []
        let logins = kept.map { SecretStore.logins.text($0.id) }
        // Before the first connection: a machine is told whose device this is.
        devices = UserDevices(defaults: defaults) { state in
            // What could not be read is not to be written over.
            if keyFailure == nil { try? SecretStore.circle.save(state, for: SecretStore.only) }
        } open: { sink in
            Circle(
                device: device, own: OwnDevice(name: UIDevice.current.name, kind: Self.kind),
                saved: circle,
                machineIds: logins.compactMap { $0.flatMap(storedMachineId(login:)) }, sink: sink)
        }
        devices.machines = self
        devices.onJoining = { [weak self] in self?.noteJoining() }
        for (record, login) in zip(kept, logins) {
            records[record.id] = record
            let machine = HubSession(
                id: record.id, customName: record.name,
                login: record.off == true || record.ssh != nil ? nil : login, device: device,
                delegate: PhoneSession(devices: devices))
            observe(machine)
            machines.append(machine)
            if record.off != true, record.ssh != nil { signIn(to: machine) }
        }
        notifier.onRespond = { [weak self] id, target, response in
            await self?.respond(to: id, about: target, with: response)
        }
        notifier.isInFront = { [weak self] target in self?.isInFront(target) ?? false }
        if !machines.isEmpty { Task { await notifier.requestAuthorization() } }
        watchNetwork()
    }

    /// With the key it has had since the app first ran here, and what was kept
    /// of the user's devices.
    private static func makeDevice() -> (Device, circle: String?, (any Error)?) {
        do {
            if let key = try SecretStore.device.find(SecretStore.only) {
                let circle = try SecretStore.circle.find(SecretStore.only)
                return (
                    try Device(key: key), circle.map { String(decoding: $0, as: UTF8.self) }, nil
                )
            }
            let key = generateDeviceKey()
            try SecretStore.device.save(key, for: SecretStore.only)
            return (try Device(key: key), nil, nil)
        } catch {
            // A key just made is one.
            return (try! Device(key: generateDeviceKey()), nil, error)
        }
    }

    // MARK: - Coming and going

    private func watchNetwork() {
        // Told of the network there is, too: that changes nothing.
        network.pathUpdateHandler = { [weak self] path in
            let online = path.status == .satisfied
            Task { @MainActor in
                self?.place = .now(online: online)
                guard online else { return }
                self?.device.networkChanged()
                self?.reconnectAll()
            }
        }
        network.start(queue: .main)
    }

    /// Looks at the networks again, e.g. for Tailscale, which was just turned on.
    func lookAround() {
        let now = Place.now(online: network.currentPath.status == .satisfied)
        if now != place { place = now }
    }

    /// Why a machine does not answer; `nil` while it does, or when it says so
    /// itself.
    func silence(of machine: HubSession) -> Silence? {
        guard !isOff(machine), ssh(of: machine) == nil, kept[machine.id] == nil,
            case .retrying(_, let trouble) = machine.state, trouble == .silent || trouble == .other
        else { return nil }
        return Silence(addresses: machine.addresses, from: place)
    }

    /// The first silent machine while none answers: with another there, the line
    /// over its sessions is enough.
    var away: (HubSession, Silence)? {
        guard !shown.contains(where: { $0.state == .connected }) else { return nil }
        return shown.lazy.compactMap { one in self.silence(of: one).map { (one, $0) } }.first
    }

    /// Whether the machine has an address on Tailscale.
    func isOnTailscale(_ machine: HubSession) -> Bool {
        machine.addresses.contains(where: isTailscales)
    }

    /// Tries the way over Tailscale, also at home, so that the machine knows of
    /// it, too.
    func tryFromAnywhere(_ machine: HubSession) async {
        guard place.tailscale, !proven.contains(machine.id), isOnTailscale(machine),
            let login = SecretStore.logins.text(machine.id)
        else { return }
        if await reachesFromAnywhere(login: login, device: device) { proven.insert(machine.id) }
    }

    /// The app is in front again.
    func cameBack() {
        lookAround()
        endLeaving()
        if asleep {
            asleep = false
            device.wake()
        }
        // Maybe on another network: now rather than after the backoff.
        reconnectAll()
        isBehind = false
        seePage()
    }

    /// Behind another app the connections stay for as long as iOS lets this
    /// one run; then they are closed.
    func wentAway() {
        isBehind = true
        seePage()
        guard leaving == .invalid else { return }
        leaving = UIApplication.shared.beginBackgroundTask(withName: "connections") { [weak self] in
            MainActor.assumeIsolated { self?.sleep() }
        }
        if leaving == .invalid { sleep() }
    }

    /// Connects again for as long as iOS lets the app run behind another one.
    private func wakeBehind() {
        guard asleep else { return }
        cameBack()
        wentAway()
    }

    private func sleep() {
        asleep = true
        device.sleep()
        endLeaving()
    }

    private func endLeaving() {
        guard leaving != .invalid else { return }
        UIApplication.shared.endBackgroundTask(leaving)
        leaving = .invalid
    }

    // MARK: - Machines

    func machine(id: UUID) -> HubSession? {
        machines.first { $0.id == id }
    }

    /// The machines that are switched on.
    var shown: [HubSession] { machines.filter { !isOff($0) } }

    /// Those this phone can start something on now.
    var ready: [HubSession] { shown.filter { $0.control && $0.state == .connected } }

    /// Those it can start something on now or in a moment, when they are there.
    var coming: [HubSession] { shown.filter { $0.control && !$0.isStopped } }

    func isOff(_ machine: HubSession) -> Bool { records[machine.id]?.off == true }

    /// Its name, also while it is off or was not reached yet.
    func name(of machine: HubSession) -> String {
        machine.customName ?? machine.hubName ?? records[machine.id]?.known ?? machine.name
    }

    /// Switched off, a machine is not connected, and nothing of it is
    /// listed or notified.
    func setOff(_ machine: HubSession, _ off: Bool) {
        guard isOff(machine) != off else { return }
        records[machine.id]?.off = off
        saveRecords()
        if off {
            machine.disconnect()
            kept.forget(machine.id)
            log.note(String(localized: "Off"), of: machine.id, named: name(of: machine))
            plan { $0.machineGone(machine.id) }
            path.removeAll { $0.session?.machine == machine.id }
            closePage(of: machine)
        } else if ssh(of: machine) != nil {
            signIn(to: machine)
        } else if let login = SecretStore.logins.text(machine.id) {
            try? machine.connect(login: login)
        }
        updateBadge()
    }

    /// What its connection is, in a word or two, and since when it is gone.
    func stateText(of machine: HubSession) -> String {
        if isOff(machine) { return String(localized: "Left out") }
        if signingIn.contains(machine.id) { return String(localized: "Connecting…") }
        guard case .retrying = machine.state, let seen = records[machine.id]?.seen
        else { return machine.stateText }
        let since = Self.since(seen)
        return switch silence(of: machine) {
        case .asleep: String(localized: "May be asleep · away since \(since)")
        case .homeOnly: String(localized: "At home only · away since \(since)")
        // It answers, or it is this phone that has no way there.
        case .offline, .tailscaleOff, nil:
            String(localized: "Reconnecting · away since \(since)")
        }
    }

    /// `14:05`, `Tuesday`, `3 Dec`: as exact as it matters.
    nonisolated static func since(_ date: Date) -> String {
        let days = Calendar.current.dateComponents([.day], from: date, to: .now).day ?? 0
        return if Calendar.current.isDateInToday(date) {
            date.formatted(date: .omitted, time: .shortened)
        } else if days < 7 {
            date.formatted(.dateTime.weekday(.wide))
        } else {
            date.formatted(.dateTime.day().month())
        }
    }

    /// The icon a machine has in lists.
    func symbol(of machine: HubSession) -> Symbol { ssh(of: machine) == nil ? .laptop : .server }

    /// What tells it from every other, also while it is off.
    func machineId(of machine: HubSession) -> String? {
        machine.machineId
            ?? SecretStore.logins.text(machine.id).flatMap(storedMachineId(login:))
            ?? records[machine.id]?.machine
    }

    /// The entry of the machine with this certificate. Nothing else may find
    /// one: a name is what a machine says of itself.
    private func entry(of id: String) -> HubSession? {
        machines.first { machineId(of: $0) == id }
    }

    /// What to call a new entry, where the machine's own name does not do.
    private func ownName(for machine: String) -> String? {
        let free = freeMachineName(name: machine, taken: machines.map(name(of:)))
        return free == machine ? nil : free
    }

    /// Takes an invitation: adds the machine it is from, or connects it again
    /// when it is here already. `tell` hears when iOS keeps the app from it,
    /// and when no longer.
    func enroll(
        _ link: String, tell: @escaping @MainActor (LocalNetworkAccess) -> Void
    ) async throws -> HubSession {
        if let keyFailure { throw keyFailure }
        let link = link.trimmingCharacters(in: .whitespacesAndNewlines)
        let enrolled = try await localNetwork.reach(
            { linkAddresses(link: link) }, unreached: isUnreached, tell: tell
        ) {
            try await device.enroll(link: link, name: UIDevice.current.name, kind: Self.kind)
        }
        let isNew = entry(of: enrolled.machineId) == nil
        let machine = try add(enrolled)
        if isNew { devices.userAdded(enrolled.machineId) }
        return machine
    }

    /// Asks iOS whether it is why a machine is not reached.
    private func noteWay(to machine: HubSession) {
        switch machine.state {
        // Behind another app nothing is allowed that the user was not asked.
        case .retrying where !asleep:
            kept.missed(machine.id) { [weak self, id = machine.id] in
                self?.places(of: id) ?? []
            } again: { [weak machine] in
                machine?.reconnect()
            }
        case .retrying, .connecting: break
        case .connected:
            kept.forget(machine.id)
            Task { await tryFromAnywhere(machine) }
        default: kept.forget(machine.id)
        }
    }

    /// Where this phone connects to on the way to a machine.
    private func places(of id: UUID) -> [String] {
        if let ssh = records[id]?.ssh { return [ssh.host] }
        return SecretStore.logins.text(id).map(linkAddresses) ?? []
    }

    /// Whether iOS lets the app through to a machine that was not reached.
    func access(to machine: HubSession) async -> LocalNetworkAccess {
        await localNetwork.now(places(of: machine.id))
    }

    static var kind: DeviceKind { UIDevice.current.model.hasPrefix("iPad") ? .tablet : .phone }

    /// The login goes to the Keychain before anything connects, so a machine
    /// never exists without its stored credential.
    private func add(_ enrolled: Enrolled) throws -> HubSession {
        let replaced = entry(of: enrolled.machineId)
        let id = replaced?.id ?? UUID()
        try SecretStore.logins.save(enrolled.login, for: id)
        arrivals[id] = nil
        guard let replaced else {
            let name = ownName(for: enrolled.machine)
            let machine = HubSession(
                id: id, customName: name, login: enrolled.login, device: device,
                delegate: PhoneSession(devices: devices))
            append(
                machine,
                record: MachineRecord(
                    id: id, name: name, known: enrolled.machine, machine: enrolled.machineId))
            return machine
        }
        replaced.disconnect()
        records[id]?.off = nil
        records[id]?.ssh = nil
        SecretStore.passwords.remove(id)
        saveRecords()
        try replaced.connect(login: enrolled.login)
        return replaced
    }

    /// Adds a machine whose hub gave this phone a login over SSH, or connects
    /// the entry it has already so. `password` when no key opens it.
    func add(
        _ access: SshAccess, joined: SshJoined, password: String?, name: String?
    ) throws -> HubSession {
        // Joining connected to the hub, which showed its certificate.
        let replaced = entry(of: joined.machineId)
        let id = replaced?.id ?? UUID()
        try SecretStore.logins.save(joined.login, for: id)
        if let password {
            try SecretStore.passwords.save(password, for: id)
        } else {
            SecretStore.passwords.remove(id)
        }
        arrivals[id] = nil
        guard let replaced else {
            let name = name ?? ownName(for: joined.machine)
            let machine = HubSession(
                id: id, customName: name, login: nil, device: device,
                delegate: PhoneSession(devices: devices))
            append(
                machine,
                record: MachineRecord(
                    id: id, name: name, known: joined.machine, machine: joined.machineId,
                    ssh: access))
            signIn(to: machine)
            devices.userAdded(joined.machineId)
            return machine
        }
        replaced.disconnect()
        records[id]?.off = nil
        records[id]?.ssh = access
        saveRecords()
        signIn(to: replaced)
        return replaced
    }

    /// The machine introduced this phone to others: takes those it does not
    /// have.
    private func meet(_ introduced: [Introduced], from machine: HubSession) {
        guard keyFailure == nil else { return }
        let new = introduced.filter { other in
            let id = try? invitationMachineId(link: other.link)
            return id != nil && !machines.contains { machineId(of: $0) == id }
        }
        guard !new.isEmpty else { return }
        // Told again, only what is new is on its way.
        let names = new.map(\.machine).filter { name in
            arrivals[machine.id]?.contains { $0.name == name } != true
        }
        arrivals[machine.id, default: []] += names.map { Arrival(name: $0) }
        let known = machines.compactMap(machineId(of:))
        Task {
            let came = await device.enrollWithAll(
                machines: introduced, known: known, name: UIDevice.current.name, kind: Self.kind)
            for one in came {
                switch one {
                case .enrolled(let enrolled):
                    do {
                        let added = try add(enrolled)
                        arrived(enrolled.machine, with: machine) { $0.machine = added.id }
                        announce(added, with: machine)
                    } catch {
                        arrived(enrolled.machine, with: machine) { $0.missed = error.userMessage }
                    }
                case .missed(let name, let reason):
                    arrived(name, with: machine) { $0.missed = Self.sentence(reason, of: name) }
                }
            }
            // One that was here by then after all is not told of.
            arrivals[machine.id]?.removeAll {
                names.contains($0.name) && $0.machine == nil && $0.missed == nil
            }
        }
    }

    private func arrived(
        _ name: String, with machine: HubSession, _ change: (inout Arrival) -> Void
    ) {
        guard let at = arrivals[machine.id]?.firstIndex(where: { $0.name == name }) else { return }
        change(&arrivals[machine.id]![at])
    }

    private func announce(_ added: HubSession, with machine: HubSession) {
        let shown = path.contains {
            if case .connected(machine.id, _) = $0 { true } else { false }
        }
        if !shown { unannounced[machine.id, default: []].append(added.id) }
    }

    /// The user has read which machines came with this one.
    func announced(_ machine: UUID) { unannounced[machine] = nil }

    private static func sentence(_ reason: EnrollError, of name: String) -> String {
        switch reason {
        case .Unreachable:
            String(localized: "Add it with a code of its own once it is on.")
        case .HubTooOld: String(localized: "Update Miniphant there")
        case .Used, .Link: String(localized: "Add it with a code of its own once it is on.")
        case .Failed(let reason): reason
        }
    }

    /// Shows a machine that was just added in place of the pages it was added
    /// on; one that was connected again is where it was. `asked` is the one
    /// the user meant, which stays as it is when this is another.
    func connected(to machine: HubSession, asked: HubSession?) {
        path.removeAll { $0.isAddMachine }
        if !path.contains(.machine(machine.id)) {
            let other = asked.flatMap { $0.id == machine.id ? nil : $0.id }
            path.append(.connected(machine.id, notReplacing: other))
        }
    }

    /// The page on which a machine is connected again, the way it was.
    func connectAgain(_ machine: HubSession, from screen: Screen? = nil) {
        open(
            ssh(of: machine) == nil ? .addMachine(machine.id) : .connectOverSsh(machine.id),
            from: screen)
    }

    /// `mphant://pair/…`, from the camera app or anywhere else. The page asks
    /// before it is taken.
    func open(_ url: URL) {
        invitation = url.absoluteString
        open(.addMachine(nil))
    }

    private func append(_ machine: HubSession, record: MachineRecord) {
        records[machine.id] = record
        observe(machine)
        machines.append(machine)
        saveRecords()
        Task { await notifier.requestAuthorization() }
    }

    // MARK: - SSH

    /// How the machine is signed in to, when it is reached over SSH.
    func ssh(of machine: HubSession) -> SshAccess? { records[machine.id]?.ssh }

    /// The machines a key opens.
    func machines(with key: SshKey) -> [HubSession] {
        machines.filter { ssh(of: $0)?.key == key.id }
    }

    /// Those whose keys are being opened right now.
    private var signingIn: Set<UUID> = []

    /// What the user signs in to the machine with.
    func auth(for access: SshAccess, of machine: UUID?) async throws -> SshAuth {
        if let key = access.key { return try await keys.auth(key) }
        guard let password = machine.flatMap(SecretStore.passwords.text) else {
            throw SshKeyError.NotAKey
        }
        return SshAuth.password(password: password)
    }

    /// The shells over SSH, by where they are and what they were opened to
    /// run. No hub keeps them: they go on here while their pages are left.
    @ObservationIgnored private var sshShells: [SshShell.Place: SshShell] = [:]

    /// The shell that runs there, or else a new one.
    func sshShell(on access: SshAccess, auth: SshAuth, running line: String? = nil) -> SshShell {
        let place = SshShell.Place(access: access, line: line)
        if let there = sshShells[place], !there.live.ended { return there }
        let shell = SshShell(access, auth: auth, line: line)
        sshShells[place] = shell
        return shell
    }

    private func signIn(to machine: HubSession) {
        guard let access = ssh(of: machine), let login = SecretStore.logins.text(machine.id) else {
            return
        }
        signingIn.insert(machine.id)
        Task {
            defer { signingIn.remove(machine.id) }
            do {
                let auth = try await auth(for: access, of: machine.id)
                // Switched off or changed meanwhile.
                guard !isOff(machine), ssh(of: machine) == access else { return }
                try machine.connect(login: login, target: access.target, auth: auth)
            } catch {
                log.note(error.userMessage, of: machine.id, named: name(of: machine))
            }
        }
    }

    /// Has the machine start its hub again, and signs in anew.
    func startHub(of machine: HubSession) async throws {
        guard let access = ssh(of: machine) else { return }
        let auth = try await auth(for: access, of: machine.id)
        let joined = try await sshJoin(
            target: access.target, auth: auth, device: preferences.deviceName, kind: Self.kind,
            listener: NoSteps())
        guard joined.machineId == machineId(of: machine) else { throw OtherMachine() }
        try SecretStore.logins.save(joined.login, for: machine.id)
        try machine.connect(login: joined.login, target: access.target, auth: auth)
    }

    /// The user said yes to the machine's new key.
    func trust(_ hostKey: String, of machine: HubSession) {
        records[machine.id]?.ssh?.hostKey = hostKey
        saveRecords()
        signIn(to: machine)
    }

    // MARK: - More about machines

    func rename(_ machine: HubSession, to name: String) {
        let name = name.trimmingCharacters(in: .whitespacesAndNewlines)
        machine.customName = name.isEmpty ? nil : name
        records[machine.id]?.name = machine.customName
        saveRecords()
    }

    /// Takes the machine off this phone alone.
    func remove(_ machine: HubSession) {
        let id = machineId(of: machine)
        drop(machine)
        if let id { devices.forget(id) }
    }

    private func drop(_ machine: HubSession) {
        machine.disconnect()
        kept.forget(machine.id)
        plan { $0.machineGone(machine.id) }
        SecretStore.logins.remove(machine.id)
        SecretStore.passwords.remove(machine.id)
        machines.removeAll { $0.id == machine.id }
        records[machine.id] = nil
        arrivals[machine.id] = nil
        unannounced[machine.id] = nil
        withdrawAsk(of: machine.id)
        saveRecords()
        path.removeAll { $0.machine == machine.id }
        closePage(of: machine)
        pageStores[machine.id] = nil
        drafts = drafts.filter { $0.key.machine != machine.id || $0.value.isHomeless }
        keepDrafts()
        readers = readers.filter { $0.key.machine != machine.id }
        preferences.mutedMachines.remove(machine.id)
        preferences.started.forget(machine.id)
        SentFiles.shared.forget(machine.id)
        log.forget(machine.id)
        updateBadge()
    }

    /// Retries every connection that waits for its next attempt, e.g. when
    /// the app comes back to the front on another network.
    func reconnectAll() {
        shown.forEach { $0.reconnect() }
    }

    /// Asks every machine for the devices paired with it, and when each was
    /// there last.
    func refreshDevices() async {
        for machine in shown { await machine.refreshDevices() }
    }

    /// What the machines say of one of the user's devices: that it is connected
    /// to one of them, or when it last was.
    func seen(_ device: CircleDevice) -> DeviceInfo? {
        shown.compactMap { $0.devices?.first { $0.id == device.infoId } }
            .max {
                ($0.connected ? .max : $0.lastSeen ?? 0) < ($1.connected ? .max : $1.lastSeen ?? 0)
            }
    }

    /// Asks every machine what is left of its agents' limits and what was paid,
    /// or only those that did not say it `lately`: for an answer a hub looks
    /// through the agents' files.
    func refreshUsage(lately: TimeInterval = 0) async {
        for machine in shown {
            let said = TimeInterval(machine.usageAnswer?.receivedAt ?? 0)
            guard Date.now.timeIntervalSince1970 - said >= lately else { continue }
            await machine.refreshUsage()
        }
    }

    private func saveRecords() {
        defaults.set(
            try? JSONEncoder().encode(machines.compactMap { records[$0.id] }),
            forKey: Self.machinesKey)
    }

    private func observe(_ machine: HubSession) {
        machine.otherNames = { [weak self, weak machine] in
            guard let self else { return [] }
            return self.machines.filter { $0 !== machine }.map(self.name(of:))
        }
        machine.onChange = { [weak self, weak machine] in
            guard let self, let machine else { return }
            self.updateBadge()
            self.sortDrafts()
            self.noteAsk(of: machine)
            self.noteWay(to: machine)
            if self.openPage?.session.machine == machine.id {
                self.openPage?.connection(machine.state == .connected)
            }
            if !self.isOff(machine) {
                self.log.note(machine.logText, of: machine.id, named: self.name(of: machine))
            }
            var record = self.records[machine.id]
            if let id = machine.machineId { record?.machine = id }
            if let name = machine.hubName { record?.known = name }
            if machine.state == .connected {
                record?.seen = .now
                if let id = machine.machineId { self.devices.letIn(id) }
            }
            // Not for every word a hub says: once a minute is exact enough.
            let kept = self.records[machine.id]
            if record?.known != kept?.known || record?.machine != kept?.machine
                || (record?.seen ?? .distantPast).timeIntervalSince(kept?.seen ?? .distantPast) > 60
            {
                self.records[machine.id] = record
                self.saveRecords()
            }
        }
        machine.onSessions = { [weak self, weak machine] sessions in
            guard let self, let machine else { return }
            self.forgetAnswered(on: machine)
            self.leaveSetUp(on: machine)
            self.sortDrafts()
            for (ref, open) in self.opened where ref.machine == machine.id {
                open.last = machine.session(id: ref.session) ?? open.last
            }
            if let page = self.openPage, page.session.machine == machine.id {
                if let session = machine.session(id: page.session.session) {
                    page.hears(session)
                } else {
                    self.closePage(of: machine)
                }
            }
            let snapshot = Self.snapshot(of: machine)
            self.plan { $0.sessions(sessions.map(Self.snapshot(of:)), on: snapshot) }
        }
        machine.onPrompts = { [weak self, weak machine] session, prompts in
            guard let self, let machine else { return }
            let said = machine.sessionChat(for: session).messages.last { $0.role == .user }
            self.draft(for: SessionRef(machine: machine.id, session: session))
                .hear(prompts, after: said?.seq ?? 0)
            self.keepDrafts()
        }
        machine.onReturned = { [weak self, weak machine] session, prompts, why in
            guard let self, let machine else { return }
            self.draft(for: SessionRef(machine: machine.id, session: session))
                .putBack(Set(prompts.map(\.key)), why: why)
            self.keepDrafts()
        }
        machine.onReset = { [weak self, weak machine] in
            guard let self, let machine else { return }
            self.renewals[machine.id, default: 0] += 1
            self.plan { $0.machineGone(machine.id) }
        }
        machine.onNotice = { [weak self, weak machine] notice in
            guard let self, let machine else { return }
            let snapshot = NoticeSnapshot(
                id: notice.id, title: notice.title, body: notice.body, session: notice.session,
                stays: notice.stays)
            let machineSnapshot = Self.snapshot(of: machine)
            self.plan { $0.notice(snapshot, on: machineSnapshot) }
            // Its banner is shown to the user at the app. One that stays is there for
            // the sessions it names, until those were looked at.
            if self.active, !notice.stays { machine.seenNotice(notice.id) }
            if let session = notice.session,
                self.inFront.contains(.session(machine: machine.id, session: session))
            {
                machine.seen(session: session)
            }
        }
        machine.onIntroduced = { [weak self, weak machine] introduced in
            guard let self, let machine else { return }
            self.meet(introduced, from: machine)
        }
        machine.onNoticesSeen = { [weak self, weak machine] ids in
            guard let self, let machine else { return }
            self.plan { $0.noticesSeen(ids, machine: machine.id) }
        }
    }

    // MARK: - Machines that ask

    /// Another machine that wants to connect to one of these, which waits for
    /// the user's answer.
    var ask: Ask? {
        for machine in shown where machine.state == .connected && machine.control {
            if let wants = machine.wantsIn { return Ask(machine: machine, wants: wants) }
        }
        return nil
    }

    /// The request each machine's notification is about.
    @ObservationIgnored private var askNotified: [UUID: UInt64] = [:]

    /// Behind another app, a notification leads to the card, whose number has
    /// to be compared before anything is allowed: it has no answers itself.
    private func noteAsk(of machine: HubSession) {
        guard let wants = machine.wantsIn, machine.control, !isOff(machine) else {
            return withdrawAsk(of: machine.id)
        }
        guard !active, askNotified[machine.id] != wants.ask, preferences.notified.contains(.waiting)
        else { return }
        askNotified[machine.id] = wants.ask
        let number = "\(wants.number.prefix(3)) \(wants.number.dropFirst(3))"
        notifier.post(
            Notifier.Note(
                id: Self.askNote(machine.id),
                title: String(localized: "\(wants.name) wants to connect"),
                body: preferences.hidesContent
                    ? String(localized: "Open Miniphant to see it")
                    : String(localized: "It asks \(name(of: machine)), on the same network.")
                        + "\n" + number))
    }

    private func withdrawAsk(of machine: UUID) {
        guard askNotified.removeValue(forKey: machine) != nil else { return }
        notifier.withdraw([Self.askNote(machine)])
    }

    private static func askNote(_ machine: UUID) -> String { "ask-\(machine.uuidString)" }

    // MARK: - The user's devices

    /// What is asked over whatever is on screen, one after another.
    var card: Asked? {
        if let ask { return .letIn(ask) }
        if let joining = devices.joining.first { return .join(joining) }
        return devices.unasked.map { .share(machine: $0.machine, $0.sharing) }
    }

    /// The questions whether to join there is a notification about.
    @ObservationIgnored private var joinNotified: Set<UInt64> = []

    /// Behind another app, a notification leads to the question: the answer on
    /// the other device may come after this phone was put away.
    private func noteJoining() {
        let answered = joinNotified.subtracting(devices.joining.map(\.number))
        joinNotified.subtract(answered)
        notifier.withdraw(answered.map(Self.joinNote))
        guard !active, preferences.notified.contains(.waiting) else { return }
        for joining in devices.joining where joinNotified.insert(joining.number).inserted {
            notifier.post(
                Notifier.Note(
                    id: Self.joinNote(joining.number), title: joining.title,
                    body: preferences.hidesContent
                        ? String(localized: "Open Miniphant to see it") : joining.meaning))
        }
    }

    private static func joinNote(_ number: UInt64) -> String { "join-\(number)" }

    // MARK: - Sessions

    /// The sessions that wait for an answer, on every machine, the longest
    /// waiting first.
    var waiting: [SessionRef] {
        shown.filter { $0.state == .connected }
            .flatMap { machine in
                machine.sessions.filter { $0.status == .blocked }
                    .map { (SessionRef(machine: machine.id, session: $0.id), $0.activeAt ?? 0) }
            }
            .sorted { $0.1 < $1.1 }.map(\.0)
    }

    private func updateBadge() {
        notifier.setBadge(shown.reduce(0) { $0 + $1.sessions.count { $0.status == .blocked } })
    }

    /// The machines that answer now; changes when one comes or goes.
    var connectedMachines: [UUID] {
        shown.filter { $0.state == .connected }.map(\.id)
    }

    func session(_ ref: SessionRef) -> Session? {
        machine(id: ref.machine)?.session(id: ref.session)
    }

    func draft(for ref: SessionRef) -> Draft {
        if let draft = drafts[ref] { return draft }
        let draft = Draft()
        drafts[ref] = draft
        return draft
    }

    /// Sends what is written to the session, now or once its machine is there
    /// again.
    func send(to ref: SessionRef, on machine: HubSession) throws {
        let draft = draft(for: ref)
        draft.sent(as: try machine.sendPrompt(draft.message, session: ref.session))
        keepDrafts()
    }

    /// Puts a message that waits into the composer again.
    func takeBack(_ message: Outgoing, to ref: SessionRef, on machine: HubSession) async {
        guard await machine.takeBack(prompt: message.id) else { return }
        draft(for: ref).putBack([message.id])
        keepDrafts()
    }

    /// Puts what came back from the session `ref` into the composer of
    /// another one.
    func move(_ ref: SessionRef, to session: String, on machine: HubSession) {
        let other = SessionRef(machine: machine.id, session: session)
        guard other != ref, let left = drafts.removeValue(forKey: ref) else { return }
        draft(for: other).takeOver(
            left, from: ref.machine, to: machine.id, upload: machine.upload)
        keepDrafts()
    }

    func discard(_ ref: SessionRef) {
        drafts[ref] = nil
        keepDrafts()
    }

    /// Keeps what is written and what waits for the next start, but for the
    /// sessions that have ended, unless it was sent and came back.
    private func keepDrafts() {
        preferences.drafts = drafts.mapValues(\.kept).filter { ref, kept in
            !kept.isEmpty && (kept.cameBack == true || mayBeThere(ref))
        }
        sortDrafts()
    }

    private func sortDrafts() {
        let now = drafts.filter { $0.value.isHomeless && !mayTake($0.key) }.keys
            .sorted { ($0.machine.uuidString, $0.session) < ($1.machine.uuidString, $1.session) }
        if now != stranded { stranded = now }
    }

    /// Not known to have ended: no other session gets its number.
    private func mayBeThere(_ ref: SessionRef) -> Bool {
        guard let machine = machine(id: ref.machine) else { return false }
        return !machine.knowsSessions || machine.session(id: ref.session) != nil
    }

    /// Its agent may still take what is written to it: one that ended may have
    /// left its shell behind.
    private func mayTake(_ ref: SessionRef) -> Bool {
        guard let machine = machine(id: ref.machine) else { return false }
        return !machine.knowsSessions || machine.session(id: ref.session)?.agent != nil
    }

    /// What reads the session's question, shared by the list and its screen.
    func reader(for ref: SessionRef) -> QuestionReader {
        if let reader = readers[ref] { return reader }
        let reader = QuestionReader()
        readers[ref] = reader
        return reader
    }

    /// The session's terminal and what its screens share.
    func open(_ ref: SessionRef, on machine: HubSession) -> OpenSession {
        if let open = opened[ref] { return open }
        let open = OpenSession(ref, on: machine)
        opened[ref] = open
        return open
    }

    /// The session as it was before it ended, when a page of it was open.
    func ended(_ ref: SessionRef) -> Session? { opened[ref]?.last }

    /// Goes on with the conversation of a session that has ended, under the
    /// number it had, so that all that led to it leads there again; or opens
    /// a new shell in the folder of one.
    func goOn(with session: Session, on machine: HubSession) async throws {
        let going = try await machine.newSession(
            in: session.cwd ?? "~", harness: session.agent, text: nil,
            vim: session.agent != nil && preferences.startsInVim, resume: session.conversation,
            was: session.conversation == nil ? nil : session.id)
        move(
            SessionRef(machine: machine.id, session: session.id), to: going.session, on: machine)
        sessionOpened(going.session, on: machine)
    }

    /// Reads along with a subagent of the session, as long as its page is on
    /// the way.
    func follow(_ subagent: String, of ref: SessionRef, on machine: HubSession) {
        followed.insert(.subagent(ref, id: subagent))
        machine.follow(session: "\(ref.session)/\(subagent)")
    }

    /// Lets go of the sessions no screen on the way shows any more.
    private func closeSessions() {
        for case .subagent(let ref, let id) in followed.subtracting(path) {
            machine(id: ref.machine)?.leave(session: "\(ref.session)/\(id)")
        }
        followed.formIntersection(path)
        let wanted = Set(path.compactMap(\.session))
        for (ref, open) in opened {
            open.forget(but: path)
            guard !wanted.contains(ref) else { continue }
            open.close()
            opened[ref] = nil
        }
    }

    // MARK: - Pages

    func pageStore(of machine: UUID) -> WKWebsiteDataStore {
        if let store = pageStores[machine] { return store }
        let store = WKWebsiteDataStore.nonPersistent()
        pageStores[machine] = store
        return store
    }

    private func closePage(of machine: HubSession) {
        guard openPage?.session.machine == machine.id else { return }
        openPage?.close()
        openPage = nil
    }

    /// Whoever goes back from a page is through with it. Left for something else, or to
    /// write about it, it stays for a while.
    private func leavePage(after before: [Screen]) {
        if let page = openPage, !page.waits, before.contains(.page(page.session)),
            !path.contains(.page(page.session)), before.starts(with: path)
        {
            page.close()
            openPage = nil
        }
        seePage()
    }

    private func seePage() { openPage?.seen(!isBehind && pageInSight != nil) }

    private func forgetAnswered(on machine: HubSession) {
        let waits = Set(machine.sessions.filter { $0.status == .blocked }.map(\.id))
        for (ref, reader) in readers where ref.machine == machine.id && !waits.contains(ref.session)
        {
            reader.forget()
        }
        asked = asked.filter { $0.key.machine != machine.id || waits.contains($0.key.session) }
    }

    // MARK: - Navigation

    /// What stands side by side now.
    var columns: Columns {
        Columns(
            path: path, window: window, listIsAway: preferences.listIsAway,
            hasMachines: !machines.isEmpty)
    }

    /// The session that is open, with whatever was opened from it.
    var current: SessionRef? { path.first(where: \.isSession)?.session }

    /// Opens `screens` from `screen`, in place of what was opened from there
    /// before; from the list, in place of everything.
    func open(_ screens: Screen..., from screen: Screen? = nil) {
        let path = path.opening(screens, from: screen)
        // Beside the list a page is there without a movement.
        var change = Transaction()
        change.disablesAnimations = !columns.isOne && path.first != self.path.first
        withTransaction(change) { self.path = path }
    }

    /// The session open last, once its machine has listed it, where nothing is
    /// open and there is room for it beside the list.
    var awaited: SessionRef? {
        guard !columns.isOne, path.isEmpty, let last = preferences.lastSession,
            let machine = machine(id: last.machine), !isOff(machine), session(last) != nil
        else { return nil }
        return last
    }

    /// The user has closed the session: where the one it stands beside is in
    /// sight, too, that stays.
    func closed(_ ref: SessionRef) {
        path =
            columns.isOne && path.last?.session == ref
            ? [] : Array(path.prefix { $0.session != ref })
        if preferences.lastSession == ref { preferences.lastSession = nil }
    }

    /// Puts the list away or brings it back; where there is no room for it, it
    /// comes over what is open.
    func toggleList() {
        if columns.fitsList { preferences.listIsAway.toggle() } else { peeks.toggle() }
    }

    /// Shows a session just started, in place of the screen it was started
    /// from.
    func sessionOpened(_ session: String, on machine: HubSession) {
        if let carried { move(carried, to: session, on: machine) }
        open(.session(SessionRef(machine: machine.id, session: session)))
    }

    /// Shows the terminal an agent is set up in, over the page it was asked
    /// for on.
    func setUpOpened(_ session: String, on machine: HubSession) {
        let ref = SessionRef(machine: machine.id, session: session)
        setUp = (ref, machine.session(id: session) != nil)
        path.append(.terminal(ref))
    }

    /// Back to that page once the command has ended, and its session with it.
    private func leaveSetUp(on machine: HubSession) {
        guard let (ref, listed) = setUp, ref.machine == machine.id else { return }
        if machine.session(id: ref.session) != nil {
            setUp?.listed = true
        } else if listed {
            setUp = nil
            path.removeAll { $0.session == ref }
        }
    }

    /// Opens a shell in `folder`, the home folder without one, and shows it.
    func openShell(in folder: String = "~", on machine: HubSession) async throws {
        let shell = try await machine.newSession(in: folder, harness: nil, text: nil, vim: false)
        sessionOpened(shell.session, on: machine)
    }

    /// Shows the shell beside an agent's session, over that: the one it has, as
    /// long as that runs, or else a new one in its folder.
    func openShell(beside session: Session, on machine: HubSession) async throws {
        let ref = SessionRef(machine: machine.id, session: session.id)
        guard openingShells.insert(ref).inserted else { return }
        defer { openingShells.remove(ref) }
        func runs(_ id: String) -> Bool { machine.session(id: id) != nil }
        let shell: String
        if let known = preferences.shells[ref], runs(known) {
            shell = known
        } else {
            shell = try await machine.newSession(
                in: session.cwd ?? "~", harness: nil, text: nil, vim: false
            ).session
            // Those of sessions that have ended are forgotten.
            var shells = preferences.shells.filter {
                $0.key.machine != machine.id || runs($0.key.session)
            }
            shells[ref] = shell
            preferences.shells = shells
        }
        let beside = Screen.session(SessionRef(machine: machine.id, session: shell))
        if path.contains(.session(ref)) {
            open(beside, from: .session(ref))
        } else {
            open(.session(ref), beside)
        }
    }

    /// What the user has in front of them, so they are not notified about
    /// it as well.
    private var inFront: Set<NotificationTarget> {
        guard active else { return [] }
        return Set(
            columns.inSight.compactMap(\.session).map {
                .session(machine: $0.machine, session: $0.session)
            })
    }

    /// Runs when the screen in front may have changed.
    func frontChanged() {
        plan()
    }

    private func isInFront(_ target: NotificationTarget) -> Bool {
        inFront.contains(target)
    }

    // MARK: - Notifications

    func setNotified(_ kind: NotificationKind, _ on: Bool) {
        if on { preferences.notified.insert(kind) } else { preferences.notified.remove(kind) }
        plan { $0.setEnabled(kind, on) }
    }

    func setNotifies(_ machine: HubSession, _ on: Bool) {
        if on {
            preferences.mutedMachines.remove(machine.id)
        } else {
            preferences.mutedMachines.insert(machine.id)
            notifier.withdraw(planner.deliveredIDs.filter { $0.contains(machine.id.uuidString) })
        }
    }

    func notificationAuthorization() async -> UNAuthorizationStatus {
        await notifier.authorization()
    }

    /// Shows a notification as they come, to see that they do.
    func testNotification() async {
        await notifier.requestAuthorization()
        notifier.post(
            Notifier.Note(
                id: "test", title: String(localized: "This is how it looks"),
                body: String(localized: "Notifications from Miniphant reach this phone.")))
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
            case .post(let note): post(note)
            case .withdraw(let ids): notifier.withdraw(ids)
            case .readQuestion(let machine, let session): readQuestion(of: session, on: machine)
            case .seenNotice(let machine, let notice): self.machine(id: machine)?.seenNotice(notice)
            }
        }
    }

    private func post(_ planned: PlannedNotification) {
        if preferences.mutedMachines.contains(where: { planned.id.contains($0.uuidString) }) {
            return
        }
        var note = Notifier.Note(
            id: planned.id, title: planned.title, subtitle: planned.subtitle, body: planned.body,
            target: planned.target, quiet: planned.quiet)
        if case .session(let machine, let session) = planned.target {
            let ref = SessionRef(machine: machine, session: session)
            // One that stays is about other sessions, too.
            if !planned.stays {
                note.subtitle = [self.session(ref)?.runs, planned.subtitle].compactMap { $0 }
                    .joined(separator: " · ")
            }
            if planned.kind == .waiting, !preferences.hidesContent, let question = asked[ref] {
                note.title = question.noticeTitle ?? note.title
                note.question = Self.answerable(question, planned.actions, preferences)
                note.offersAll = !question.notice.isWhole
            }
        }
        if preferences.hidesContent {
            note.body = String(localized: "Open Miniphant to see it")
            if planned.kind == .notices { note.title = String(localized: "Notices") }
        }
        notifier.post(note)
    }

    /// The question a notification can be answered to. Not with the app lock
    /// on: whoever holds the phone could answer past it. Nor when it does not
    /// show all that would be allowed.
    static func answerable(
        _ question: Question, _ actions: NotificationActions, _ preferences: Preferences
    ) -> Question? {
        guard case .answer = actions, !preferences.locksApp, question.notice.isWhole else {
            return nil
        }
        return question
    }

    private func readQuestion(of session: String, on id: UUID) {
        guard let machine = machine(id: id) else { return }
        Task {
            guard let question = try? await machine.question(session: session) else { return }
            asked[SessionRef(machine: id, session: session)] = question
            plan { $0.question(question.notice.text, session: session, machine: id) }
        }
    }

    private static func snapshot(of machine: HubSession) -> MachineSnapshot {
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
            id: session.id, agent: session.agent.map(agentTitle), run: session.run,
            name: session.name, title: session.title, status: status)
    }

    private func respond(
        to id: String, about target: NotificationTarget?, with response: Notifier.Response
    ) async {
        switch response {
        case .open, .showAll:
            plan { $0.opened(id) }
            guard case .session(let machine, let session) = target else { return }
            let ref = SessionRef(machine: machine, session: session)
            open(.session(ref))
            // Then only the agent's own screen has it.
            if response == .showAll, asked[ref]?.cut == true { path.append(.terminal(ref)) }
        case .answer(let index, let words):
            guard case .session(let id, let session) = target, let machine = machine(id: id),
                // The answer is to what the notification showed, not to
                // whatever the agent asks by now.
                let question = asked[SessionRef(machine: id, session: session)],
                question.choices.indices.contains(index)
            else { return }
            // One that was there before the lock was put on still has its answers.
            guard Self.answerable(question, .answer, preferences) != nil else {
                return plan {
                    $0.unanswered(
                        session: session, machine: id,
                        problem: String(localized: "Open Miniphant to answer"))
                }
            }
            wakeBehind()
            let problem = await machine.answered(
                session, question, with: question.choices[index], words: words)
            if let problem {
                plan { $0.unanswered(session: session, machine: id, problem: problem) }
            }
        }
    }
}

extension HubSession {
    /// Gives an answer from a notification, and says what is to be done when it
    /// did not arrive. It waits for the connection, which iOS may have had
    /// closed since the question came. The hub presses nothing when something
    /// else is asked by then.
    func answered(
        _ session: String, _ question: Question, with choice: Choice, words: String?,
        within patience: Duration = .seconds(15)
    ) async -> String? {
        let end = ContinuousClock.now + patience
        while state != .connected, ContinuousClock.now < end {
            try? await Task.sleep(for: .milliseconds(50))
        }
        do {
            switch try await answer(
                session: session, seen: question.seen, keys: choice.keys, text: words)
            {
            case .pressed: return nil
            case .changed:
                return String(
                    localized:
                        "Answer what it asks now. The question had changed, and nothing was pressed."
                )
            }
        } catch {
            return String(localized: "Answer again: the connection broke off before it arrived.")
        }
    }
}

extension AppModel: KnownMachines {
    var connecting: [String] { shown.compactMap(\.machineId) }

    func name(of machine: String) -> String? { entry(of: machine).map(name(of:)) }

    func keep(_ enrolled: Enrolled) throws { _ = try add(enrolled) }

    func drop(_ machines: [String]) { machines.compactMap(entry(of:)).forEach(drop) }
}

/// A machine another one introduced this phone to: on its way, here, or not.
struct Arrival: Identifiable {
    let name: String
    /// Once it is one of this phone's.
    var machine: UUID?
    /// Why it did not come.
    var missed: String?

    var id: String { name }
}

/// Another hub than the entry's answers where it was.
struct OtherMachine: LocalizedError {
    var errorDescription: String? {
        String(
            localized:
                "This is not the machine this phone was connected to: its certificate is another. Either Miniphant was set up anew there, or something else answers in its place. Check the machine before you connect it again."
        )
    }
}

/// For joining a machine again where nobody watches it.
private final class NoSteps: SshJoinListener {
    func step(step: SshStep) {}
}
