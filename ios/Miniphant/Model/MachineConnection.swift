import Foundation
import MphantFFI
import Observation

/// One paired machine: its hub connection and what the hub reports.
///
/// The phone's part of macos/Sources/Miniphant/Model/MachineConnection.swift:
/// sessions, bots, approvals, conversations and Check connection. The Mac's
/// calls, the bot's browser, connectors, archives and the hub on this Mac
/// are not here; see ios/README.md for why the two are not one module.
@MainActor
@Observable
final class MachineConnection: Identifiable {
    enum State: Equatable {
        case connecting
        case connected
        /// The connection failed and the client core is retrying.
        case retrying(reason: String)
        /// The hub no longer knows this device, e.g. after a revoke.
        case rejected
        /// The hub's certificate is not the one from the pairing link.
        case untrusted(reason: String)
        /// The Keychain holds no usable pairing link for this machine.
        case linkMissing
    }

    let id: UUID
    /// The name the user gave this machine; the hub's own name otherwise.
    var customName: String?
    private(set) var state: State
    private(set) var address: String?
    /// The relay the user chose for this machine, used over the hub's.
    private(set) var relay: String?
    /// The relay the machine's link names, which its hub keeps current.
    private(set) var hubRelay: String?
    private(set) var hubName: String?
    /// The protocol version the hub announced; 0 until it did.
    private(set) var hubProtocol: UInt32 = 0
    /// False while the hub cannot reach herdr on its machine.
    private(set) var herdrOnline = true
    /// Whether this device may send prompts and keys and manage bots.
    private(set) var control = true
    private(set) var sessions: [Session] = []
    private(set) var bots: [Bot] = []
    /// What waits for the user's decision on this machine.
    private(set) var approvals: [Approval] = []

    /// Runs after every hub event.
    @ObservationIgnored var onChange: (() -> Void)?
    /// Runs with the sessions of every hub update while the hub can see
    /// herdr; while it cannot, it reports none, which says nothing.
    @ObservationIgnored var onSessions: (([Session]) -> Void)?
    /// Runs when what the hub reported is gone.
    @ObservationIgnored var onReset: (() -> Void)?
    @ObservationIgnored var onNotice: ((Notice) -> Void)?
    @ObservationIgnored var onApprovals: (([Approval]) -> Void)?
    /// Runs when a bot, by name, finished answering the message `seq`.
    @ObservationIgnored var onAnswered: ((String, UInt64) -> Void)?
    @ObservationIgnored var onChatCleared: ((String) -> Void)?
    @ObservationIgnored var onChatSeen: ((String, UInt64) -> Void)?
    @ObservationIgnored var onNoticesSeen: (([UInt64]) -> Void)?
    /// Runs when the hub moved to another relay, with the new pairing link.
    @ObservationIgnored var onLinkChanged: ((String) -> Void)?
    @ObservationIgnored private var seenSaid: [String: UInt64] = [:]
    @ObservationIgnored private var chats: [String: ChatLog] = [:]
    @ObservationIgnored private var sessionChats: [String: ChatLog] = [:]
    @ObservationIgnored private var hub: Hub?
    @ObservationIgnored private var link: String?
    /// Identifies the current hub so late events of a replaced one are dropped.
    @ObservationIgnored private var generation = 0

    /// `link` is `nil` when the Keychain no longer holds one for this machine.
    init(id: UUID, customName: String?, link: String?, relay: String? = nil) {
        self.id = id
        self.customName = customName
        self.relay = relay
        state = .linkMissing
        if let link {
            // A stored link that no longer parses is as good as none.
            try? connect(link: link)
        }
    }

    var name: String {
        customName ?? hubName ?? address ?? "Machine"
    }

    /// True in the states that end the connection for good.
    var isStopped: Bool {
        switch state {
        case .rejected, .untrusted, .linkMissing: true
        case .connecting, .connected, .retrying: false
        }
    }

    /// Whether the hub shows a session's files and changes (protocol 14).
    var showsFiles: Bool { hubProtocol >= 14 }

    /// What a section header or Settings says about the connection, or
    /// `nil` while it is up.
    var stateText: String? {
        switch state {
        case .connected: herdrOnline ? nil : "herdr is not running"
        case .connecting: "connecting"
        case .retrying: "offline"
        case .rejected: "no longer paired"
        case .untrusted: "certificate changed"
        case .linkMissing: "pairing link missing"
        }
    }

    func session(id: String) -> Session? {
        sessions.first { $0.id == id }
    }

    func bot(named name: String) -> Bot? {
        bots.first { $0.name == name }
    }

    /// Who asks for an approval: the bot's title, or a device paired with
    /// the hub.
    func asker(of approval: Approval) -> String {
        approval.bot.map { bot(named: $0)?.title ?? $0 } ?? "A device"
    }

    // MARK: - Conversations

    func chat(for bot: String) -> ChatLog {
        if let chat = chats[bot] { return chat }
        let chat = ChatLog()
        chats[bot] = chat
        return chat
    }

    /// Fetches the end of a bot's conversation, now and after every
    /// reconnect from here on; live messages are applied on top.
    func loadHistory(for bot: String) async {
        let chat = chat(for: bot)
        chat.followed = true
        guard state == .connected, let hub else { return }
        chat.beginLoading()
        do {
            chat.finishLoading(try await hub.history(bot: bot, limit: 200))
        } catch {
            chat.failLoading(error.userMessage)
        }
    }

    func sessionChat(for session: String) -> ChatLog {
        if let chat = sessionChats[session] { return chat }
        let chat = ChatLog()
        sessionChats[session] = chat
        return chat
    }

    /// Has the hub send a session's conversation, now and after every
    /// reconnect until `leave(session:)`.
    func follow(session: String) async {
        let chat = sessionChat(for: session)
        chat.followed = true
        guard state == .connected, let hub else { return }
        let generation = generation
        let listener = SessionChatEvents { [weak self, weak chat] event in
            guard let self, let chat, self.generation == generation,
                self.sessionChats[session] === chat
            else { return }
            switch event {
            case .message(let message): chat.apply(message)
            case .cleared: chat.clear()
            }
        }
        chat.beginLoading()
        do {
            let history = try await hub.followSession(
                session: session, limit: 200, listener: listener)
            guard sessionChats[session] === chat else { return }
            chat.finishLoading(history)
        } catch {
            guard sessionChats[session] === chat else { return }
            chat.failLoading(error.userMessage)
        }
    }

    /// Stops following a session's conversation and forgets it: the hub
    /// numbers its messages anew each time it is followed.
    func leave(session: String) {
        guard sessionChats.removeValue(forKey: session) != nil, state == .connected, let hub
        else { return }
        Task { try? await hub.leaveSession(session: session) }
    }

    // MARK: - Connection

    /// Replaces the hub connection with one for `link`.
    func connect(link: String) throws {
        let address = try pairingLinkAddress(link: link)
        generation += 1
        let generation = generation
        let observer = HubEvents { [weak self] event in
            guard let self, self.generation == generation else { return }
            self.handle(event)
        }
        hub = try Hub.connect(link: link, observer: observer)
        self.link = link
        if let relay { try? hub?.setRelay(host: relay) }
        self.address = address
        hubRelay = try? pairingLinkRelay(link: link)
        state = .connecting
        sessions = []
        bots = []
        approvals = []
        chats = [:]
        sessionChats = [:]
        herdrOnline = true
        seenSaid = [:]
        onReset?()
    }

    /// Drops the connection; the client core stops when its hub is released.
    func disconnect() {
        generation += 1
        hub = nil
    }

    /// Retries a failed connection now instead of after the backoff.
    func reconnect() {
        hub?.reconnect()
    }

    /// Connects once more, apart from the live connection, from whatever
    /// network the phone is on now. A success also retries the live one.
    func check() async throws -> ConnectionCheck {
        guard let link else { throw HubError.Closed(message: "This machine has no pairing link.") }
        let check = try await checkConnection(link: link, relay: relay)
        if case .reached = check { hub?.reconnect() }
        return check
    }

    /// Reaches the machine through the relay `host` instead of the one its
    /// hub names, or through that one again when `host` is empty.
    func setRelay(_ host: String) throws {
        let typed = host.trimmingCharacters(in: .whitespacesAndNewlines)
        var chosen: String?
        if !typed.isEmpty {
            guard let clean = relayHost(text: typed) else {
                throw HubError.InvalidLink(message: "“\(typed)” is not a relay host.")
            }
            chosen = clean
        }
        try hub?.setRelay(host: chosen)
        relay = chosen
    }

    // MARK: - Commands

    func prompt(_ text: String, session: String) async throws {
        try await liveHub().prompt(session: session, text: text)
    }

    func press(_ keys: [String], session: String) async throws {
        try await liveHub().keys(session: session, keys: keys)
    }

    func read(session: String, lines: UInt32) async throws -> String {
        try await liveHub().read(session: session, lines: lines)
    }

    func folder(_ path: String, session: String) async throws -> Folder {
        try await liveHub().files(session: session, path: path)
    }

    func file(_ path: String, session: String) async throws -> FileText {
        try await liveHub().readFile(session: session, path: path)
    }

    func changes(session: String, turn: UInt32?) async throws -> Changes {
        try await liveHub().diff(session: session, turn: turn)
    }

    func question(session: String) async throws -> Question? {
        try await liveHub().question(session: session)
    }

    /// Presses `keys` if the session still asks the question `seen`.
    func answer(session: String, seen: String, keys: [String]) async throws -> Answered {
        try await liveHub().answer(session: session, seen: seen, keys: keys)
    }

    func say(_ text: String, to bot: String) async throws {
        try await liveHub().say(bot: bot, text: text)
    }

    func stop(_ bot: String) async throws {
        try await liveHub().stop(bot: bot)
    }

    func setMode(_ mode: String, of bot: String) async throws {
        try await liveHub().setBotMode(bot: bot, mode: mode)
    }

    func retry(_ problem: UInt64, bot: String) async throws {
        _ = try await liveHub().retry(bot: bot, problem: problem)
    }

    func newChat(with bot: String) async throws {
        try await liveHub().newChat(bot: bot)
    }

    /// Says the bot's conversation is seen here down to `seq`; every device
    /// then withdraws what it notified about it.
    func seen(_ bot: String, upTo seq: UInt64) {
        guard state == .connected, let hub, seenSaid[bot].map({ seq > $0 }) ?? true else { return }
        seenSaid[bot] = seq
        Task { try? await hub.seen(bot: bot, seq: seq) }
    }

    func seenNotice(_ id: UInt64) {
        guard id != 0, state == .connected, let hub else { return }
        Task { try? await hub.seenNotice(notice: id) }
    }

    func decide(_ approval: UInt64, allow: Bool) async throws {
        try await liveHub().decide(approval: approval, allow: allow)
    }

    private func liveHub() throws -> Hub {
        guard let hub else {
            throw HubError.Rejected(message: "This phone is not paired with the machine.")
        }
        return hub
    }

    // MARK: - Hub events

    private func handle(_ event: HubEvents.Event) {
        switch event {
        case .status(.connecting):
            state = .connecting
        case .status(.connected):
            state = .connected
            reloadFollowedChats()
        case .status(.retrying(let reason)):
            state = .retrying(reason: reason)
        case .status(.rejected):
            stop(.rejected)
        case .status(.untrusted(let reason)):
            stop(.untrusted(reason: reason))
        case .machine(let machine):
            apply(machine)
        case .bots(let bots):
            if self.bots != bots { self.bots = bots }
            chats = chats.filter { name, _ in bots.contains { $0.name == name } }
        case .approvals(let approvals):
            apply(approvals)
        case .notice(let notice):
            onNotice?(notice)
        case .chatMessage(let bot, let message):
            chat(for: bot).apply(message)
        case .chatAnswered(let bot, let seq):
            onAnswered?(bot, seq)
        case .chatCleared(let bot):
            chat(for: bot).clear()
            seenSaid[bot] = nil
            onChatCleared?(bot)
        case .chatSeen(let bot, let seq):
            onChatSeen?(bot, seq)
        case .noticesSeen(let ids):
            onNoticesSeen?(ids)
        case .relayChanged(let link):
            self.link = link
            hubRelay = try? pairingLinkRelay(link: link)
            onLinkChanged?(link)
        }
        onChange?()
    }

    private func stop(_ state: State) {
        self.state = state
        hub = nil
        sessions = []
        bots = []
        chats = [:]
        sessionChats = [:]
        apply([])
        onReset?()
    }

    private func apply(_ approvals: [Approval]) {
        guard self.approvals != approvals else { return }
        self.approvals = approvals
        onApprovals?(approvals)
    }

    private func reloadFollowedChats() {
        for (bot, chat) in chats where chat.followed {
            Task { await loadHistory(for: bot) }
        }
        for (session, chat) in sessionChats where chat.followed {
            Task { await follow(session: session) }
        }
    }

    private func apply(_ machine: Machine) {
        // Hubs repeat snapshots; only real changes should redraw.
        if hubName != machine.name { hubName = machine.name }
        if hubProtocol != machine.protocol { hubProtocol = machine.protocol }
        if herdrOnline != machine.online { herdrOnline = machine.online }
        if control != machine.control { control = machine.control }
        if sessions != machine.sessions { sessions = machine.sessions }
        if machine.online { onSessions?(machine.sessions) }
    }
}

/// Receives hub callbacks on the client core's threads and replays them, in
/// order, on the main actor.
private final class HubEvents: HubObserver {
    enum Event: Sendable {
        case status(Status)
        case machine(Machine)
        case bots([Bot])
        case approvals([Approval])
        case notice(Notice)
        case chatMessage(String, ChatMessage)
        case chatAnswered(String, UInt64)
        case chatCleared(String)
        case chatSeen(String, UInt64)
        case noticesSeen([UInt64])
        case relayChanged(String)
    }

    private let deliver: @MainActor @Sendable (Event) -> Void

    init(deliver: @escaping @MainActor @Sendable (Event) -> Void) {
        self.deliver = deliver
    }

    func statusChanged(status: Status) { post(.status(status)) }
    func machineChanged(machine: Machine) { post(.machine(machine)) }
    func botsChanged(bots: [Bot]) { post(.bots(bots)) }
    func approvalsChanged(approvals: [Approval]) { post(.approvals(approvals)) }
    func notice(notice: Notice) { post(.notice(notice)) }
    func chatMessage(bot: String, message: ChatMessage) { post(.chatMessage(bot, message)) }
    func chatAnswered(bot: String, seq: UInt64) { post(.chatAnswered(bot, seq)) }
    func chatCleared(bot: String) { post(.chatCleared(bot)) }
    // Calls are the Mac's and Android's; the phone app does not start one.
    func callAudio(audio: Data) {}
    func callInterrupted() {}
    func callEnded(reason: String?) {}
    func chatSeen(bot: String, seq: UInt64) { post(.chatSeen(bot, seq)) }
    func noticesSeen(notices: [UInt64]) { post(.noticesSeen(notices)) }
    func relayChanged(link: String) { post(.relayChanged(link)) }

    private func post(_ event: Event) {
        // The main queue is serial, which keeps events in the hub's order.
        DispatchQueue.main.async { [deliver] in
            MainActor.assumeIsolated { deliver(event) }
        }
    }
}

/// Hears one followed session's conversation and replays it on the main actor.
private final class SessionChatEvents: SessionChatListener {
    enum Event: Sendable {
        case message(ChatMessage)
        case cleared
    }

    private let deliver: @MainActor @Sendable (Event) -> Void

    init(deliver: @escaping @MainActor @Sendable (Event) -> Void) {
        self.deliver = deliver
    }

    func message(message: ChatMessage) { post(.message(message)) }
    func cleared() { post(.cleared) }

    private func post(_ event: Event) {
        DispatchQueue.main.async { [deliver] in
            MainActor.assumeIsolated { deliver(event) }
        }
    }
}
