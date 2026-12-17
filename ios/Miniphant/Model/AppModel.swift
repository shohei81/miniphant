import Foundation
import MphantFFI
import NotificationRules
import Observation
import SwiftUI
import UserNotifications

/// The paired machines, what the screens show, and the notifications about
/// what the machines report.
@MainActor
@Observable
final class AppModel {
    enum Tab: String, CaseIterable {
        case sessions, bots, inbox

        var title: String { rawValue.capitalized }
    }

    enum ThemeChoice: String, CaseIterable {
        case light, dark, system

        var title: String { rawValue.capitalized }

        var scheme: ColorScheme? {
            switch self {
            case .light: .light
            case .dark: .dark
            case .system: nil
            }
        }
    }

    /// Something that waits for the user, as the inbox lists it.
    enum InboxItem: Identifiable {
        case approval(MachineConnection, Approval)
        case session(MachineConnection, Session)

        var id: String {
            switch self {
            case .approval(let machine, let approval): "a/\(machine.id)/\(approval.id)"
            case .session(let machine, let session): "s/\(machine.id)/\(session.id)"
            }
        }
    }

    private(set) var machines: [MachineConnection] = []
    var tab: Tab = .sessions
    var sessionsPath: [Screen] = []
    var botsPath: [Screen] = []
    var inboxPath: [Screen] = []
    /// Shown over everything: pairing a machine, or pairing one again.
    var pairing: PairingRequest?
    var showsSettings = false
    var themeChoice: ThemeChoice {
        didSet { defaults.set(themeChoice.rawValue, forKey: Key.theme) }
    }
    /// The kinds of notification switched on, on this phone.
    private(set) var notified = Set(NotificationKind.allCases)
    /// True while the app is in front; set from the scene's phase.
    var active = true {
        didSet { plan() }
    }

    struct PairingRequest: Identifiable {
        /// The machine to give a new link; `nil` for a new machine.
        var machine: UUID?
        var id: String { machine?.uuidString ?? "new" }
    }

    @ObservationIgnored private let notifier = Notifier()
    @ObservationIgnored private var planner = NotificationPlanner()
    @ObservationIgnored private let defaults = UserDefaults.standard

    private enum Key {
        static let machines = "machines"
        static let theme = "theme"
        static let notificationsOff = "notificationsOff"
    }

    private struct MachineRecord: Codable {
        let id: UUID
        var name: String?
        var relay: String?
    }

    init() {
        themeChoice = defaults.string(forKey: Key.theme).flatMap(ThemeChoice.init) ?? .system
        let off = Set(defaults.stringArray(forKey: Key.notificationsOff) ?? [])
        notified = Set(NotificationKind.allCases.filter { !off.contains($0.rawValue) })
        planner = NotificationPlanner(enabled: notified)
        let records =
            (defaults.data(forKey: Key.machines))
            .flatMap { try? JSONDecoder().decode([MachineRecord].self, from: $0) } ?? []
        machines = records.map {
            MachineConnection(
                id: $0.id, customName: $0.name, link: PairingStore.link(for: $0.id),
                relay: $0.relay)
        }
        machines.forEach(observe)
        notifier.onRespond = { [weak self] id, target, response in
            self?.respond(to: id, about: target, with: response)
        }
        notifier.isInFront = { [weak self] target in self?.isInFront(target) ?? false }
        if !machines.isEmpty { Task { await notifier.requestAuthorization() } }
    }

    // MARK: - Machines

    func machine(id: UUID) -> MachineConnection? {
        machines.first { $0.id == id }
    }

    /// Pairs a new machine. The link goes to the Keychain before anything
    /// connects, so a machine never exists without its stored credential.
    func addMachine(link: String, name: String?) throws {
        let id = UUID()
        _ = try pairingLinkAddress(link: link)
        try PairingStore.save(link, for: id)
        let machine = MachineConnection(id: id, customName: name, link: link)
        observe(machine)
        machines.append(machine)
        saveRecords()
        Task { await notifier.requestAuthorization() }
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

    func setRelay(_ machine: MachineConnection, to host: String) throws {
        try machine.setRelay(host)
        saveRecords()
    }

    func remove(_ machine: MachineConnection) {
        machine.disconnect()
        plan { $0.machineGone(machine.id) }
        PairingStore.remove(for: machine.id)
        machines.removeAll { $0.id == machine.id }
        saveRecords()
        let gone: (Screen) -> Bool = {
            switch $0 {
            case .session(let ref), .pane(let ref): ref.machine == machine.id
            case .bot(let ref): ref.machine == machine.id
            }
        }
        sessionsPath.removeAll(where: gone)
        botsPath.removeAll(where: gone)
        inboxPath.removeAll(where: gone)
        updateBadge()
    }

    /// Retries every connection that waits for its next attempt, e.g. when
    /// the app comes back to the front on another network.
    func reconnectAll() {
        machines.forEach { $0.reconnect() }
    }

    private func saveRecords() {
        let records = machines.map {
            MachineRecord(id: $0.id, name: $0.customName, relay: $0.relay)
        }
        defaults.set(try? JSONEncoder().encode(records), forKey: Key.machines)
    }

    private func observe(_ machine: MachineConnection) {
        machine.onChange = { [weak self] in self?.updateBadge() }
        machine.onSessions = { [weak self, weak machine] sessions in
            guard let self, let machine else { return }
            let snapshot = Self.snapshot(of: machine)
            self.plan { $0.sessions(sessions.map(Self.snapshot(of:)), on: snapshot) }
        }
        machine.onReset = { [weak self, weak machine] in
            guard let self, let machine else { return }
            self.plan { $0.machineGone(machine.id) }
        }
        machine.onNotice = { [weak self, weak machine] notice in
            guard let self, let machine else { return }
            let snapshot = NoticeSnapshot(
                id: notice.id, title: notice.title, body: notice.body, bot: notice.bot,
                botTitle: notice.bot.flatMap { machine.bot(named: $0)?.title })
            let machineSnapshot = Self.snapshot(of: machine)
            self.plan { $0.notice(snapshot, on: machineSnapshot) }
            // Its banner is shown to the user at the app.
            if self.active { machine.seenNotice(notice.id) }
        }
        machine.onApprovals = { [weak self, weak machine] approvals in
            guard let self, let machine else { return }
            let list = approvals.map {
                ApprovalSnapshot(
                    id: $0.id, title: $0.title, detail: $0.detail, bot: $0.bot,
                    asker: machine.asker(of: $0))
            }
            let snapshot = Self.snapshot(of: machine)
            self.plan { $0.approvals(list, on: snapshot) }
        }
        machine.onAnswered = { [weak self, weak machine] bot, seq in
            guard let self, let machine else { return }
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
        machine.onLinkChanged = { [id = machine.id] link in
            // Kept in place of the old link, so the next start goes there.
            try? PairingStore.save(link, for: id)
        }
    }

    // MARK: - What waits

    /// Approvals from every machine, then the sessions that wait for an
    /// answer.
    var inbox: [InboxItem] {
        machines.flatMap { machine in machine.approvals.map { InboxItem.approval(machine, $0) } }
            + machines.flatMap { machine in
                machine.sessions.filter { $0.state == .blocked }.map {
                    InboxItem.session(machine, $0)
                }
            }
    }

    private func updateBadge() {
        notifier.setBadge(inbox.count)
    }

    // MARK: - Navigation

    /// Shows `screen` on the tab it belongs to, over that tab's root.
    func show(_ screen: Screen) {
        switch screen {
        case .session, .pane:
            tab = .sessions
            sessionsPath = [screen]
        case .bot:
            tab = .bots
            botsPath = [screen]
        }
    }

    /// The screen on top of the shown tab.
    private var topScreen: Screen? {
        switch tab {
        case .sessions: sessionsPath.last
        case .bots: botsPath.last
        case .inbox: inboxPath.last
        }
    }

    /// What the user has in front of them, so they are not notified about
    /// it as well.
    private var inFront: InFront? {
        guard active, pairing == nil, !showsSettings else { return nil }
        switch topScreen {
        case .session(let ref), .pane(let ref):
            return .session(machine: ref.machine, session: ref.session)
        case .bot(let ref):
            return .bot(machine: ref.machine, bot: ref.bot)
        case nil:
            return tab == .inbox ? .inbox : nil
        }
    }

    /// Runs when the screen in front may have changed.
    func frontChanged() {
        plan()
    }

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

    /// Says that the user is looking at the end of the bot's conversation,
    /// when they are: what was notified about it is withdrawn everywhere.
    func chatSeen(_ ref: BotRef) {
        guard isInFront(.bot(machine: ref.machine, bot: ref.bot)),
            let machine = machine(id: ref.machine),
            let last = machine.chat(for: ref.bot).messages.last
        else { return }
        machine.seen(ref.bot, upTo: last.seq)
    }

    // MARK: - Notifications

    func setNotified(_ kind: NotificationKind, _ on: Bool) {
        if on { notified.insert(kind) } else { notified.remove(kind) }
        defaults.set(
            NotificationKind.allCases.filter { !notified.contains($0) }.map(\.rawValue),
            forKey: Key.notificationsOff)
        plan { $0.setEnabled(kind, on) }
    }

    func notificationAuthorization() async -> UNAuthorizationStatus {
        await notifier.authorization()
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

    private static func snapshot(of machine: MachineConnection) -> MachineSnapshot {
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

    private func announceReply(of bot: String, to seq: UInt64, on machine: MachineConnection) {
        let chat = machine.chat(for: bot)
        guard let reply = chat.lastReply else { return }
        let routine = chat.messages.first { $0.seq == seq && $0.role == .routine }
        let snapshot = ReplySnapshot(
            seq: reply.seq,
            text: reply.role == .bot ? Markdown.plainText(reply.text, limit: 240) : reply.text,
            routine: routine.map { Markdown.plainText($0.text, limit: 60) })
        let title = machine.bot(named: bot)?.title ?? bot
        let machineSnapshot = Self.snapshot(of: machine)
        plan { $0.answered(snapshot, bot: bot, title: title, on: machineSnapshot) }
    }

    private func respond(
        to id: String, about target: NotificationTarget?, with response: Notifier.Response
    ) {
        switch response {
        case .open:
            plan { $0.opened(id) }
            switch target {
            case .session(let machine, let session):
                show(.session(SessionRef(machine: machine, session: session)))
            case .bot(let machine, let bot):
                show(.bot(BotRef(machine: machine, bot: bot)))
            case .approval:
                tab = .inbox
                inboxPath = []
            case nil:
                break
            }
        case .decide(let allow):
            guard case .approval(let id, let approval) = target, let machine = machine(id: id)
            else { return }
            Task { try? await machine.decide(approval, allow: allow) }
        case .answer(let key):
            guard case .session(let id, let session) = target, let machine = machine(id: id)
            else { return }
            Task {
                // Keys go only to the question the hub reads now.
                guard let question = try? await machine.question(session: session) else { return }
                _ = try? await machine.answer(session: session, seen: question.seen, keys: [key])
            }
        }
    }
}
