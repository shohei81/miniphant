import Foundation

/// The kinds of notification, each with a switch of its own in Settings ›
/// Notifications, in the order that page lists them.
public enum NotificationKind: String, CaseIterable, Sendable {
    case waiting, finished, notices

    public var title: String {
        switch self {
        case .waiting: "Sessions waiting for you"
        case .finished: "Sessions that finished"
        case .notices: "Notices"
        }
    }

    public var detail: String {
        switch self {
        case .waiting: "An agent needs your answer."
        case .finished: "An agent finished its work."
        case .notices: "Something an agent or another device wants you to see now."
        }
    }
}

/// How notifications read in the app's language. What an agent asks and what
/// a notice says stay as they were written.
public struct NotificationWords: Sendable {
    /// The titles, with the agent's name or, for a shell, the session's.
    public var waiting: @Sendable (String) -> String
    public var finished: @Sendable (String) -> String

    public init(
        waiting: @escaping @Sendable (String) -> String,
        finished: @escaping @Sendable (String) -> String
    ) {
        self.waiting = waiting
        self.finished = finished
    }

    public static let english = NotificationWords(
        waiting: { "\($0) is waiting for you" }, finished: { "\($0) finished" })
    public static let japanese = NotificationWords(
        waiting: { "\($0)が返事を待っています" }, finished: { "\($0)が終わりました" })
}

/// What a notification opens, and what the user can have in front of them.
public enum NotificationTarget: Hashable, Sendable {
    case session(machine: UUID, session: String)
}

/// What a notification can be answered with, without opening the app.
public enum NotificationActions: Sendable {
    case none
    /// The keys in `NotificationPlanner.answerKeys`, on a waiting session:
    /// the numbered choices agents ask with.
    case answer
}

/// One notification to show, replacing any earlier one with its `id`.
public struct PlannedNotification: Equatable, Sendable {
    public var id: String
    public var kind: NotificationKind
    public var title: String
    public var subtitle: String
    public var body: String
    public var target: NotificationTarget?
    public var actions: NotificationActions
    /// Shown before and posted again with more in it: not news, so without
    /// a sound.
    public var quiet: Bool
    /// It goes only once the hub says that it was seen.
    public var stays = false
}

/// What the app does about notifications after an event.
public enum NotificationEffect: Equatable, Sendable {
    case post(PlannedNotification)
    /// Takes these notifications away, if they still show.
    case withdraw([String])
    /// Reads what the session asks, and hands it to
    /// `question(_:session:machine:)`.
    case readQuestion(machine: UUID, session: String)
    /// Tells the machine's hub the notice was seen here, so every other
    /// device withdraws it.
    case seenNotice(machine: UUID, notice: UInt64)
}

/// A paired machine, as far as its notifications name it.
public struct MachineSnapshot: Equatable, Sendable {
    public var id: UUID
    public var name: String
    /// Whether this device may answer: a read-only one gets no actions.
    public var control: Bool

    public init(id: UUID, name: String, control: Bool) {
        self.id = id
        self.name = name
        self.control = control
    }
}

public struct SessionSnapshot: Equatable, Sendable {
    public enum Status: Sendable {
        case blocked, done, other
    }

    public var id: String
    /// What people call the agent in it; `nil` for a shell.
    public var agent: String?
    /// Which run of the agent it is.
    public var run: String?
    public var name: String
    public var title: String?
    public var status: Status

    public init(
        id: String, agent: String?, run: String? = nil, name: String, title: String?,
        status: Status
    ) {
        self.id = id
        self.agent = agent
        self.run = run
        self.name = name
        self.title = title
        self.status = status
    }
}

public struct NoticeSnapshot: Equatable, Sendable {
    /// The hub's number for it.
    public var id: UInt64
    public var title: String
    public var body: String
    /// The session it is about, when there is one.
    public var session: String?
    /// It is about others, too: that this one is in front does not make it seen.
    public var stays: Bool

    public init(id: UInt64, title: String, body: String, session: String?, stays: Bool = false) {
        self.id = id
        self.title = title
        self.body = body
        self.session = session
        self.stays = stays
    }
}

/// Decides what to post and what to withdraw, from what the hubs report and
/// what the user has in front of them: one notification per session that
/// starts waiting, one per session that finishes, and one per notice. Each
/// goes once what it is about is answered or seen, here or on any other
/// device, and those of a kind go when the kind is switched off. It shows
/// nothing itself.
public struct NotificationPlanner: Sendable {
    /// The keys a waiting session's notification offers.
    public static let answerKeys = ["1", "2", "3"]
    /// How many of the last lines with text of what a session asks its
    /// notification shows.
    static let questionShown = 6
    /// Seen notices remembered, so one reported after the news is not
    /// shown; the hub repeats at most 64.
    static let seenNoticesKept = 256

    public var words: NotificationWords
    public private(set) var enabled: Set<NotificationKind>
    /// The sessions on screen, with the app in front.
    public private(set) var inFront: Set<NotificationTarget> = []

    private struct SessionKey: Hashable {
        let machine: UUID
        let session: String

        var target: NotificationTarget { .session(machine: machine, session: session) }
    }

    private struct NoticeKey: Hashable {
        let machine: UUID
        let notice: UInt64
    }

    private struct Delivered {
        let kind: NotificationKind
        let machine: UUID
        let target: NotificationTarget?
    }

    private var machines: [UUID: MachineSnapshot] = [:]
    /// Each machine's sessions at its last report; none for a machine not
    /// heard from since it connected, whose first report is the baseline.
    private var sessions: [UUID: [String: SessionSnapshot]] = [:]
    private var questions: [SessionKey: String] = [:]
    private var seenNotices: [NoticeKey] = []
    /// What is posted and not withdrawn yet, by id.
    private var delivered: [String: Delivered] = [:]

    public init(
        enabled: Set<NotificationKind> = Set(NotificationKind.allCases),
        words: NotificationWords = .english
    ) {
        self.enabled = enabled
        self.words = words
    }

    /// The ids of what shows now, for tests and logs.
    public var deliveredIDs: Set<String> { Set(delivered.keys) }

    // MARK: - Events

    /// A machine's sessions. Notifies about those that started waiting since
    /// the last report, and those that finished from another state;
    /// withdraws what no longer holds. The first report after connecting is
    /// only the baseline. An agent that was cut off, as by a restart of its
    /// machine, did not finish: another run of it is there now.
    public mutating func sessions(_ list: [SessionSnapshot], on machine: MachineSnapshot)
        -> [NotificationEffect]
    {
        machines[machine.id] = machine
        let before = sessions[machine.id]
        sessions[machine.id] = Dictionary(list.map { ($0.id, $0) }, uniquingKeysWith: { a, _ in a })
        guard let before else { return [] }
        var effects: [NotificationEffect] = []
        var gone: [String] = []
        for session in list {
            let key = SessionKey(machine: machine.id, session: session.id)
            let was = before[session.id]?.status
            if was == .blocked, session.status != .blocked {
                questions[key] = nil
                gone.append(Self.waitingID(key))
            }
            // Looked at somewhere, or started again.
            if was == .done, session.status != .done { gone.append(Self.finishedID(key)) }
            guard !inFront.contains(key.target) else { continue }
            switch session.status {
            case .blocked where was != .blocked:
                if post(waiting(session, on: machine), into: &effects) {
                    effects.append(.readQuestion(machine: machine.id, session: session.id))
                }
            case .done where was != nil && was != .done && before[session.id]?.run == session.run:
                post(finished(session, on: machine), into: &effects)
            default:
                break
            }
        }
        for id in before.keys where sessions[machine.id]?[id] == nil {
            let key = SessionKey(machine: machine.id, session: id)
            questions[key] = nil
            gone += [Self.waitingID(key), Self.finishedID(key)]
        }
        return withdraw(gone) + effects
    }

    /// What a waiting session asks, its choices included, read for its
    /// notification; shown there, without a sound, if it still waits.
    public mutating func question(_ text: String, session: String, machine: UUID)
        -> [NotificationEffect]
    {
        let key = SessionKey(machine: machine, session: session)
        // A full-screen agent pads its lines with spaces to the width of
        // the terminal.
        let question = text.split(separator: "\n", omittingEmptySubsequences: false)
            .map { $0.replacing(/\s+$/, with: "") }
            .filter { !$0.isEmpty }
            .suffix(Self.questionShown)
            .joined(separator: "\n")
        guard !question.isEmpty, delivered[Self.waitingID(key)] != nil,
            let snapshot = sessions[machine]?[session], let machineSnapshot = machines[machine]
        else { return [] }
        questions[key] = question
        var note = waiting(snapshot, on: machineSnapshot)
        note.quiet = true
        var effects: [NotificationEffect] = []
        post(note, into: &effects)
        return effects
    }

    /// An answer given on a waiting session's notification did not reach
    /// it: its notification says why, if it still waits.
    public mutating func unanswered(session: String, machine: UUID, problem: String)
        -> [NotificationEffect]
    {
        guard let snapshot = sessions[machine]?[session], snapshot.status == .blocked,
            let machineSnapshot = machines[machine]
        else { return [] }
        var note = waiting(snapshot, on: machineSnapshot)
        note.body = problem
        var effects: [NotificationEffect] = []
        post(note, into: &effects)
        return effects
    }

    /// Something an agent or another device wants the user to see now. One
    /// already seen on another device is not shown; one about a session in
    /// front counts as seen, as on every hub.
    public mutating func notice(_ notice: NoticeSnapshot, on machine: MachineSnapshot)
        -> [NotificationEffect]
    {
        machines[machine.id] = machine
        if seenNotices.contains(NoticeKey(machine: machine.id, notice: notice.id)) { return [] }
        let target = notice.session.map {
            NotificationTarget.session(machine: machine.id, session: $0)
        }
        if let target, !notice.stays, inFront.contains(target) {
            return [.seenNotice(machine: machine.id, notice: notice.id)]
        }
        let session = notice.session.flatMap { sessions[machine.id]?[$0] }
        var effects: [NotificationEffect] = []
        post(
            PlannedNotification(
                id: Self.noticeID(machine.id, notice.id), kind: .notices, title: notice.title,
                subtitle: notice.stays
                    ? machine.name : session.map { place($0, on: machine) } ?? machine.name,
                body: notice.body, target: target, actions: .none, quiet: false,
                stays: notice.stays),
            into: &effects)
        return effects
    }

    /// These notices were seen on some device.
    public mutating func noticesSeen(_ ids: [UInt64], machine: UUID) -> [NotificationEffect] {
        for id in ids where !seenNotices.contains(NoticeKey(machine: machine, notice: id)) {
            seenNotices.append(NoticeKey(machine: machine, notice: id))
        }
        if seenNotices.count > Self.seenNoticesKept {
            seenNotices.removeFirst(seenNotices.count - Self.seenNoticesKept)
        }
        return withdraw(ids.map { Self.noticeID(machine, $0) })
    }

    /// The user clicked a notification, which the system takes away. A
    /// notice so counts as seen, on every device.
    public mutating func opened(_ id: String) -> [NotificationEffect] {
        delivered[id] = nil
        let parts = id.split(separator: "/")
        guard parts.count == 3, parts[0] == "notice", let notice = UInt64(parts[2]),
            let machine = UUID(uuidString: String(parts[1]))
        else { return [] }
        return [.seenNotice(machine: machine, notice: notice)]
    }

    /// The user has these sessions in front of them now, or none: what was
    /// notified about them goes.
    public mutating func setInFront(_ inFront: Set<NotificationTarget>) -> [NotificationEffect] {
        guard inFront != self.inFront else { return [] }
        self.inFront = inFront
        let seen = delivered.compactMap { id, note in
            note.target.map(inFront.contains) == true ? id : nil
        }
        return withdraw(seen.sorted())
    }

    /// Switches a kind on or off; switched off, what shows of it goes.
    public mutating func setEnabled(_ kind: NotificationKind, _ on: Bool) -> [NotificationEffect] {
        if on {
            enabled.insert(kind)
            return []
        }
        enabled.remove(kind)
        return withdraw(delivered.compactMap { id, note in note.kind == kind ? id : nil }.sorted())
    }

    /// The machine was removed, or its connection started anew: what was
    /// notified about it goes, and its next report is a new baseline.
    public mutating func machineGone(_ machine: UUID) -> [NotificationEffect] {
        sessions[machine] = nil
        questions = questions.filter { $0.key.machine != machine }
        return withdraw(
            delivered.compactMap { id, note in note.machine == machine ? id : nil }.sorted())
    }

    // MARK: - Ids

    private static func waitingID(_ key: SessionKey) -> String {
        "waiting/\(key.machine.uuidString)/\(key.session)"
    }

    private static func finishedID(_ key: SessionKey) -> String {
        "finished/\(key.machine.uuidString)/\(key.session)"
    }

    private static func noticeID(_ machine: UUID, _ notice: UInt64) -> String {
        "notice/\(machine.uuidString)/\(notice)"
    }

    // MARK: - Helpers

    private func waiting(_ session: SessionSnapshot, on machine: MachineSnapshot)
        -> PlannedNotification
    {
        let key = SessionKey(machine: machine.id, session: session.id)
        return PlannedNotification(
            id: Self.waitingID(key), kind: .waiting,
            title: words.waiting(session.agent ?? session.name),
            subtitle: place(session, on: machine),
            body: questions[key] ?? session.title ?? "", target: key.target,
            actions: machine.control ? .answer : .none, quiet: false)
    }

    private func finished(_ session: SessionSnapshot, on machine: MachineSnapshot)
        -> PlannedNotification
    {
        let key = SessionKey(machine: machine.id, session: session.id)
        return PlannedNotification(
            id: Self.finishedID(key), kind: .finished,
            title: words.finished(session.agent ?? session.name),
            subtitle: place(session, on: machine), body: session.title ?? "",
            target: key.target, actions: .none, quiet: false)
    }

    private func place(_ session: SessionSnapshot, on machine: MachineSnapshot) -> String {
        [machine.name, session.name].filter { !$0.isEmpty }.joined(separator: " · ")
    }

    /// Posts unless its kind is switched off; says whether it did.
    @discardableResult
    private mutating func post(
        _ note: PlannedNotification, into effects: inout [NotificationEffect]
    )
        -> Bool
    {
        guard enabled.contains(note.kind), let machine = note.machine else { return false }
        delivered[note.id] = Delivered(
            kind: note.kind, machine: machine, target: note.stays ? nil : note.target)
        effects.append(.post(note))
        return true
    }

    /// Withdraws those of `ids` that show.
    private mutating func withdraw(_ ids: [String]) -> [NotificationEffect] {
        let showing = ids.filter { delivered.removeValue(forKey: $0) != nil }
        return showing.isEmpty ? [] : [.withdraw(showing)]
    }
}

extension PlannedNotification {
    /// The machine it is about, from its id.
    fileprivate var machine: UUID? {
        let parts = id.split(separator: "/")
        return parts.count >= 2 ? UUID(uuidString: String(parts[1])) : nil
    }
}
