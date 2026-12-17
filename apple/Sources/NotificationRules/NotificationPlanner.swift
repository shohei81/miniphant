import Foundation

/// The kinds of notification, each with a switch of its own in Settings ›
/// Notifications, in the order that page lists them.
public enum NotificationKind: String, CaseIterable, Sendable {
    case approvals, waiting, finished, replies, routines, notices

    public var title: String {
        switch self {
        case .approvals: "Approvals"
        case .waiting: "Sessions waiting for you"
        case .finished: "Sessions that finished"
        case .replies: "Replies from bots"
        case .routines: "Results of routines"
        case .notices: "Notices from bots"
        }
    }

    public var detail: String {
        switch self {
        case .approvals: "A bot may only do something once you allow it."
        case .waiting: "A session needs your answer."
        case .finished: "An agent finished its work."
        case .replies: "A bot finished answering while its chat was not open."
        case .routines: "What a bot found or did when one of its routines ran."
        case .notices: "Something a bot wants you to see now."
        }
    }
}

/// What a notification opens.
public enum NotificationTarget: Hashable, Sendable {
    case session(machine: UUID, session: String)
    case bot(machine: UUID, bot: String)
    /// The inbox, where approvals from every machine are answered.
    case approval(machine: UUID, id: UInt64)
}

/// What the user has in front of them, so they are not notified about it
/// as well.
public enum InFront: Hashable, Sendable {
    /// A session's pane.
    case session(machine: UUID, session: String)
    /// A bot's conversation, with its pending approvals.
    case bot(machine: UUID, bot: String)
    /// Everything that waits: sessions and approvals.
    case inbox
}

/// What a notification can be answered with, without opening the app.
public enum NotificationActions: Sendable {
    case none
    /// Allow and Deny, on an approval.
    case decide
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
}

/// What the app does about notifications after an event.
public enum NotificationEffect: Equatable, Sendable {
    case post(PlannedNotification)
    /// Takes these notifications away, if they still show.
    case withdraw([String])
    /// Reads the end of the session's terminal, usually its question, and
    /// hands it to `question(_:session:machine:)`.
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
    public var agent: String
    public var title: String
    public var workspace: String
    public var status: Status

    public init(id: String, agent: String, title: String, workspace: String, status: Status) {
        self.id = id
        self.agent = agent
        self.title = title
        self.workspace = workspace
        self.status = status
    }
}

public struct ApprovalSnapshot: Equatable, Sendable {
    public var id: UInt64
    public var title: String
    public var detail: String
    /// The bot that asks, by name; `nil` for another device.
    public var bot: String?
    /// Who asks, as the user knows them: the bot's title, or "A device".
    public var asker: String

    public init(id: UInt64, title: String, detail: String, bot: String?, asker: String) {
        self.id = id
        self.title = title
        self.detail = detail
        self.bot = bot
        self.asker = asker
    }
}

/// A bot's answer, as a notification shows it.
public struct ReplySnapshot: Equatable, Sendable {
    public var seq: UInt64
    /// Plain text, cut to what a notification shows.
    public var text: String
    /// The routine whose instruction the bot answered; `nil` for the user's
    /// message.
    public var routine: String?

    public init(seq: UInt64, text: String, routine: String?) {
        self.seq = seq
        self.text = text
        self.routine = routine
    }
}

public struct NoticeSnapshot: Equatable, Sendable {
    /// The hub's number for it; 0 from a hub too old to number notices.
    public var id: UInt64
    public var title: String
    public var body: String
    public var bot: String?
    public var botTitle: String?

    public init(id: UInt64, title: String, body: String, bot: String?, botTitle: String?) {
        self.id = id
        self.title = title
        self.body = body
        self.bot = bot
        self.botTitle = botTitle
    }
}

/// Decides what to post and what to withdraw, from what the hubs report and
/// what the user has in front of them: one notification per approval and
/// per session that starts waiting, one per session that finishes, one per
/// bot for its latest reply and one for its latest routine result while its
/// chat is not in front, and one per notice. Each goes once what it is
/// about is answered or seen, here or on any other device, and those of a
/// kind go when the kind is switched off. It shows nothing itself.
public struct NotificationPlanner: Sendable {
    /// The keys a waiting session's notification offers.
    public static let answerKeys = ["1", "2", "3"]
    /// How much of a waiting session's terminal to read for its question,
    /// and how many of its last lines with text the notification shows.
    public static let questionLines: UInt32 = 12
    static let questionShown = 6
    /// Seen notices remembered, so one reported after the news is not
    /// shown; the hub repeats at most 64.
    static let seenNoticesKept = 256

    public private(set) var enabled: Set<NotificationKind>
    public private(set) var inFront: InFront?

    private struct SessionKey: Hashable {
        let machine: UUID
        let session: String
    }

    private struct BotKey: Hashable {
        let machine: UUID
        let bot: String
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
    private var approvals: [UUID: [UInt64: ApprovalSnapshot]] = [:]
    /// The message each reply or routine notification shows, by its id.
    private var replies: [String: UInt64] = [:]
    /// How far each bot's conversation was seen, here or on another device.
    private var seenUpTo: [BotKey: UInt64] = [:]
    private var seenNotices: [NoticeKey] = []
    /// Numbers notices from a hub too old to number them; they never
    /// replace one another.
    private var unnumbered = 0
    /// What is posted and not withdrawn yet, by id.
    private var delivered: [String: Delivered] = [:]

    public init(enabled: Set<NotificationKind> = Set(NotificationKind.allCases)) {
        self.enabled = enabled
    }

    /// The ids of what shows now, for tests and logs.
    public var deliveredIDs: Set<String> { Set(delivered.keys) }

    // MARK: - Events

    /// A machine's sessions, while its hub can see herdr. Notifies about
    /// those that started waiting since the last report, and those that
    /// finished from another state; withdraws what no longer holds. The
    /// first report after connecting is only the baseline.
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
            // Looked at in herdr, or started again.
            if was == .done, session.status != .done { gone.append(Self.finishedID(key)) }
            switch session.status {
            case .blocked where was != .blocked:
                if !sees(.waiting, key), post(waiting(session, on: machine), into: &effects) {
                    effects.append(.readQuestion(machine: machine.id, session: session.id))
                }
            case .done where was != nil && was != .done:
                if !sees(.finished, key) { post(finished(session, on: machine), into: &effects) }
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

    /// The end of a waiting session's terminal, read for its notification;
    /// shown there, without a sound, if it still waits.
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

    /// A machine's pending approvals: one notification for each not known
    /// before, and those decided anywhere are withdrawn.
    public mutating func approvals(_ list: [ApprovalSnapshot], on machine: MachineSnapshot)
        -> [NotificationEffect]
    {
        machines[machine.id] = machine
        let before = approvals[machine.id] ?? [:]
        approvals[machine.id] = Dictionary(
            list.map { ($0.id, $0) }, uniquingKeysWith: { a, _ in a })
        var effects: [NotificationEffect] = []
        for approval in list where before[approval.id] == nil {
            if sees(approval, on: machine.id) { continue }
            post(
                PlannedNotification(
                    id: Self.approvalID(machine.id, approval.id), kind: .approvals,
                    title: "\(approval.asker) asks: \(approval.title)", subtitle: machine.name,
                    body: approval.detail,
                    target: .approval(machine: machine.id, id: approval.id),
                    actions: machine.control ? .decide : .none, quiet: false),
                into: &effects)
        }
        let decided = before.keys.filter { approvals[machine.id]?[$0] == nil }
        return withdraw(decided.map { Self.approvalID(machine.id, $0) }) + effects
    }

    /// A bot finished answering: its reply, or its routine's result, unless
    /// its chat is in front or was seen that far already.
    public mutating func answered(
        _ reply: ReplySnapshot, bot: String, title: String, on machine: MachineSnapshot
    ) -> [NotificationEffect] {
        machines[machine.id] = machine
        let key = BotKey(machine: machine.id, bot: bot)
        if inFront == .bot(machine: machine.id, bot: bot) { return [] }
        if let seen = seenUpTo[key], reply.seq <= seen { return [] }
        let kind: NotificationKind = reply.routine == nil ? .replies : .routines
        let id = Self.botID(kind, key)
        var effects: [NotificationEffect] = []
        let posted = post(
            PlannedNotification(
                id: id, kind: kind, title: title,
                subtitle: reply.routine.map { "Routine: \($0) · \(machine.name)" } ?? machine.name,
                body: reply.text, target: .bot(machine: machine.id, bot: bot),
                actions: .none, quiet: false),
            into: &effects)
        if posted { replies[id] = reply.seq }
        return effects
    }

    /// A bot's conversation was seen down to `seq` on some device: its
    /// replies and routine results up to there are old news.
    public mutating func chatSeen(bot: String, upTo seq: UInt64, machine: UUID)
        -> [NotificationEffect]
    {
        let key = BotKey(machine: machine, bot: bot)
        seenUpTo[key] = seq
        let ids = [Self.botID(.replies, key), Self.botID(.routines, key)].filter {
            replies[$0].map { $0 <= seq } ?? false
        }
        ids.forEach { replies[$0] = nil }
        return withdraw(ids)
    }

    /// A bot's conversation started over, and its numbers with it.
    public mutating func chatCleared(bot: String, machine: UUID) {
        seenUpTo[BotKey(machine: machine, bot: bot)] = nil
    }

    /// Something a bot or another device wants the user to see now. One
    /// already seen on another device is not shown.
    public mutating func notice(_ notice: NoticeSnapshot, on machine: MachineSnapshot)
        -> [NotificationEffect]
    {
        machines[machine.id] = machine
        if notice.id != 0, seenNotices.contains(NoticeKey(machine: machine.id, notice: notice.id)) {
            return []
        }
        let number: String
        if notice.id == 0 {
            unnumbered += 1
            number = "local-\(unnumbered)"
        } else {
            number = String(notice.id)
        }
        var effects: [NotificationEffect] = []
        post(
            PlannedNotification(
                id: "notice/\(machine.id.uuidString)/\(number)", kind: .notices,
                title: notice.title, subtitle: notice.botTitle ?? notice.bot ?? machine.name,
                body: notice.body,
                target: notice.bot.map { .bot(machine: machine.id, bot: $0) },
                actions: .none, quiet: false),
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
        return withdraw(ids.map { "notice/\(machine.uuidString)/\($0)" })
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

    /// The user has something else in front of them: what was notified
    /// about it goes.
    public mutating func setInFront(_ inFront: InFront?) -> [NotificationEffect] {
        guard inFront != self.inFront else { return [] }
        self.inFront = inFront
        guard inFront != nil else { return [] }
        let seen = delivered.compactMap { id, note in sees(note) ? id : nil }
        if case .bot(let machine, let bot) = inFront {
            let key = BotKey(machine: machine, bot: bot)
            replies[Self.botID(.replies, key)] = nil
            replies[Self.botID(.routines, key)] = nil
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
        approvals[machine] = nil
        questions = questions.filter { $0.key.machine != machine }
        seenUpTo = seenUpTo.filter { $0.key.machine != machine }
        let ids = delivered.compactMap { id, note in note.machine == machine ? id : nil }.sorted()
        ids.forEach { replies[$0] = nil }
        return withdraw(ids)
    }

    // MARK: - Ids

    private static func waitingID(_ key: SessionKey) -> String {
        "waiting/\(key.machine.uuidString)/\(key.session)"
    }

    private static func finishedID(_ key: SessionKey) -> String {
        "finished/\(key.machine.uuidString)/\(key.session)"
    }

    private static func approvalID(_ machine: UUID, _ id: UInt64) -> String {
        "approval/\(machine.uuidString)/\(id)"
    }

    /// One per bot and kind: a newer reply replaces the earlier one.
    private static func botID(_ kind: NotificationKind, _ key: BotKey) -> String {
        "\(kind == .routines ? "routine" : "reply")/\(key.machine.uuidString)/\(key.bot)"
    }

    // MARK: - Helpers

    private func waiting(_ session: SessionSnapshot, on machine: MachineSnapshot)
        -> PlannedNotification
    {
        let key = SessionKey(machine: machine.id, session: session.id)
        return PlannedNotification(
            id: Self.waitingID(key), kind: .waiting, title: "\(session.agent) is waiting for you",
            subtitle: place(session, on: machine),
            body: questions[key] ?? session.title,
            target: .session(machine: machine.id, session: session.id),
            actions: machine.control ? .answer : .none, quiet: false)
    }

    private func finished(_ session: SessionSnapshot, on machine: MachineSnapshot)
        -> PlannedNotification
    {
        PlannedNotification(
            id: Self.finishedID(SessionKey(machine: machine.id, session: session.id)),
            kind: .finished, title: "\(session.agent) finished",
            subtitle: place(session, on: machine), body: session.title,
            target: .session(machine: machine.id, session: session.id), actions: .none,
            quiet: false)
    }

    private func place(_ session: SessionSnapshot, on machine: MachineSnapshot) -> String {
        [machine.name, session.workspace].filter { !$0.isEmpty }.joined(separator: " · ")
    }

    private func sees(_ kind: NotificationKind, _ key: SessionKey) -> Bool {
        switch inFront {
        case .session(let machine, let session): machine == key.machine && session == key.session
        case .inbox: kind == .waiting
        case .bot, nil: false
        }
    }

    private func sees(_ approval: ApprovalSnapshot, on machine: UUID) -> Bool {
        switch inFront {
        case .inbox: true
        case .bot(let m, let bot): m == machine && bot == approval.bot
        case .session, nil: false
        }
    }

    private func sees(_ note: Delivered) -> Bool {
        switch (note.kind, note.target) {
        case (.waiting, .session(let machine, let session)),
            (.finished, .session(let machine, let session)):
            return sees(note.kind, SessionKey(machine: machine, session: session))
        case (.approvals, .approval(let machine, let id)):
            guard let approval = approvals[machine]?[id] else { return inFront == .inbox }
            return sees(approval, on: machine)
        case (.replies, .bot(let machine, let bot)), (.routines, .bot(let machine, let bot)):
            return inFront == .bot(machine: machine, bot: bot)
        default:
            return false
        }
    }

    /// Posts unless its kind is switched off; says whether it did.
    @discardableResult
    private mutating func post(
        _ note: PlannedNotification, into effects: inout [NotificationEffect]
    )
        -> Bool
    {
        guard enabled.contains(note.kind), let machine = note.machine else { return false }
        delivered[note.id] = Delivered(kind: note.kind, machine: machine, target: note.target)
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
