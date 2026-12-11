import Foundation
import MphantFFI
import Observation

/// One paired machine: its hub connection and what the hub reports.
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
        /// The keychain holds no usable pairing link for this machine.
        case linkMissing
    }

    /// Sessions that changed their need for the user in one hub update.
    struct BlockedChange {
        var began: [Session] = []
        var ended: [String] = []
    }

    let id: UUID
    /// The name the user gave this machine; the hub's own name otherwise.
    var customName: String?
    /// Set for the machine the app paired by itself with the hub on this
    /// Mac, whatever address that hub listens on.
    var onThisMac = false
    private(set) var state: State
    private(set) var address: String?
    /// The relay the user chose for this machine, used over the hub's.
    private(set) var relay: String?
    /// The relay the machine's link names, which its hub keeps current.
    private(set) var hubRelay: String?
    private(set) var hubName: String?
    /// False while the hub cannot reach herdr on its machine.
    private(set) var herdrOnline = true
    /// Whether this device may send prompts and keys and manage bots.
    private(set) var control = true
    /// The herdr socket the hub follows, a path on the hub's machine.
    private(set) var herdrSocket = ""
    private(set) var sessions: [Session] = []
    private(set) var bots: [Bot] = []
    /// What waits for the user's decision on this machine.
    private(set) var approvals: [Approval] = []
    /// The hub's connectors, from `loadConnectors()`.
    private(set) var connectors: [Connector]?
    /// The roles a new bot can start from, from `loadRoles()`.
    private(set) var roles: [BotRole]?

    /// Runs after every change to `state` or `sessions`.
    @ObservationIgnored var onChange: ((BlockedChange) -> Void)?
    @ObservationIgnored var onNotice: ((Notice) -> Void)?
    /// Runs when the list of approvals changes, with the ones that are new
    /// and the ids that are gone.
    @ObservationIgnored var onApprovals: (([Approval], [UInt64]) -> Void)?
    /// Runs when a bot, by name, finished answering.
    @ObservationIgnored var onAnswered: ((String) -> Void)?
    /// Runs when the hub ended the voice call, with its reason if it gave one.
    @ObservationIgnored var onCallEnded: ((String?) -> Void)?
    /// Runs when a bot's conversation was seen, on any device, down to a
    /// message.
    @ObservationIgnored var onChatSeen: ((String, UInt64) -> Void)?
    /// Runs when notices, by id, were seen on any device.
    @ObservationIgnored var onNoticesSeen: (([UInt64]) -> Void)?
    /// How far each bot's conversation was last said to be seen from here.
    @ObservationIgnored private var seenSaid: [String: UInt64] = [:]
    /// Where the bot's voice goes for the length of a call. The hub delivers
    /// it on a thread of its own, which is why it is not kept on the main actor.
    @ObservationIgnored private let callAudio = Guarded<CallAudio?>(nil)
    /// Conversations by bot name, kept from the first message or first look.
    @ObservationIgnored private var chats: [String: ChatLog] = [:]
    /// Conversations of the sessions a view follows, by session id.
    @ObservationIgnored private var sessionChats: [String: ChatLog] = [:]
    @ObservationIgnored private var hub: Hub?
    /// Identifies the current hub so late events of a replaced one are dropped.
    @ObservationIgnored private var generation = 0
    /// Statuses in the last update with herdr online; `nil` until the first.
    @ObservationIgnored private var knownStatuses: [String: SessionStatus]?

    /// `link` is `nil` when the keychain no longer holds one for this machine.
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

    /// True when the hub runs on this Mac, so its sessions can be attached to
    /// directly through the local herdr.
    var isLocal: Bool {
        onThisMac || (address.map(HubAddress.isLoopback) ?? false)
    }

    /// True in the states that end the connection for good: nothing more
    /// arrives until the machine is paired again.
    var isStopped: Bool {
        switch state {
        case .rejected, .untrusted, .linkMissing: true
        case .connecting, .connected, .retrying: false
        }
    }

    /// Voice settings live on the hub and need control access to change.
    var canChangeVoice: Bool {
        state == .connected && control
    }

    func session(id: String) -> Session? {
        sessions.first { $0.id == id }
    }

    func bot(named name: String) -> Bot? {
        bots.first { $0.name == name }
    }

    /// The bot's conversation as far as this device has seen it.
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

    /// The conversation of a session this device follows; empty until
    /// `follow(session:)` has loaded it.
    func sessionChat(for session: String) -> ChatLog {
        if let chat = sessionChats[session] { return chat }
        let chat = ChatLog()
        sessionChats[session] = chat
        return chat
    }

    /// Has the hub send a session's conversation, now and after every
    /// reconnect until `leave(session:)`: the end of it, then each change.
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
            // Left, or replaced by a new connection, while the hub answered.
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

    /// Replaces the hub connection with one for `link`.
    func connect(link: String) throws {
        let address = try pairingLinkAddress(link: link)
        generation += 1
        let generation = generation
        let observer = HubEvents(callAudio: callAudio) { [weak self] event in
            guard let self, self.generation == generation else { return }
            self.handle(event)
        }
        hub = try Hub.connect(link: link, observer: observer)
        if let relay { try? hub?.setRelay(host: relay) }
        self.address = address
        hubRelay = try? pairingLinkRelay(link: link)
        state = .connecting
        sessions = []
        bots = []
        approvals = []
        connectors = nil
        roles = nil
        chats = [:]
        sessionChats = [:]
        herdrOnline = true
        knownStatuses = nil
        seenSaid = [:]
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

    /// Reaches the machine through the relay `host` instead of the one its
    /// hub names, or through that one again when `host` is `nil` or empty.
    func setRelay(_ host: String?) throws {
        let typed = host?.trimmingCharacters(in: .whitespacesAndNewlines) ?? ""
        var chosen: String?
        if !typed.isEmpty {
            guard let clean = relayHost(text: typed) else {
                throw LocalHub.Problem(message: "“\(typed)” is not a relay host.")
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

    func engines() async throws -> [EngineChoice] {
        try await liveHub().engines()
    }

    /// Stores a secret in the hub's vault. Problems that asked for a key
    /// under that name can be tried again from now on.
    func setSecret(_ secret: String, named name: String) async throws {
        try await liveHub().setSecret(name: name, secret: secret)
        chats.values.forEach { $0.keyStored(name) }
    }

    func createBot(
        name: String, title: String, engine: String, model: String?, cwd: String?,
        instructions: String
    ) async throws {
        try await liveHub().createBot(
            name: name, title: title, engine: engine, model: model, cwd: cwd,
            instructions: instructions)
    }

    func editBot(
        _ name: String, title: String, engine: String, model: String?, cwd: String?,
        instructions: String
    ) async throws {
        let before = bot(named: name)
        try await liveHub().editBot(
            bot: name, title: title, engine: engine, model: model, cwd: cwd,
            instructions: instructions)
        if before?.engine != engine || before?.model != model {
            chats[name]?.engineChanged()
        }
    }

    func instructions(of bot: String) async throws -> String {
        try await liveHub().instructions(bot: bot)
    }

    func removeBot(_ name: String) async throws {
        try await liveHub().removeBot(bot: name)
    }

    func say(_ text: String, to bot: String) async throws {
        try await liveHub().say(bot: bot, text: text)
    }

    func stop(_ bot: String) async throws {
        try await liveHub().stop(bot: bot)
    }

    /// Has the bot answer again the message that ended in the problem
    /// message `problem`, without the user typing it again.
    func retry(_ problem: UInt64, bot: String) async throws {
        _ = try await liveHub().retry(bot: bot, problem: problem)
    }

    /// The error behind a problem message as the hub kept it, with keys and
    /// tokens removed.
    func problemDetail(_ problem: UInt64, bot: String) async throws -> String {
        try await liveHub().problemDetail(bot: bot, problem: problem)
    }

    func newChat(with bot: String) async throws {
        try await liveHub().newChat(bot: bot)
    }

    /// Says the bot's conversation is seen here down to `seq`: on screen at
    /// its end, with the app in front. Every device then withdraws what it
    /// notified about it. An older hub refuses; that changes nothing.
    func seen(_ bot: String, upTo seq: UInt64) {
        guard state == .connected, let hub, seenSaid[bot].map({ seq > $0 }) ?? true else { return }
        seenSaid[bot] = seq
        Task { try? await hub.seen(bot: bot, seq: seq) }
    }

    /// Says a notice was seen here: its notification was opened, or shown
    /// while the app was in front. A hub too old to say gives notices id 0.
    func seenNotice(_ id: UInt64) {
        guard id != 0, state == .connected, let hub else { return }
        Task { try? await hub.seenNotice(notice: id) }
    }

    func decide(_ approval: UInt64, allow: Bool) async throws {
        try await liveHub().decide(approval: approval, allow: allow)
    }

    /// The speech-to-speech model the hub uses for calls, if one is chosen.
    func voice() async throws -> VoiceSettings? {
        try await liveHub().voice()
    }

    func setVoice(_ voice: VoiceSettings?) async throws {
        try await liveHub().setVoice(voice: voice)
    }

    /// Has the hub place a voice call with a bot. The bot's voice goes to
    /// `audio` from now on; what is returned takes the microphone's sound,
    /// on any thread.
    func startCall(with bot: String, audio: CallAudio) async throws -> @Sendable (Data) -> Void {
        let hub = try liveHub()
        callAudio.withLock { $0 = audio }
        do {
            try await hub.startCall(bot: bot)
        } catch {
            releaseCallAudio()
            throw error
        }
        return { hub.sendCallAudio(audio: $0) }
    }

    func endCall() async throws {
        try await liveHub().endCall()
    }

    func releaseCallAudio() {
        callAudio.withLock { $0 = nil }
    }

    func setRoutine(_ routine: Routine, bot: String) async throws {
        try await liveHub().setRoutine(bot: bot, routine: routine)
    }

    func removeRoutine(_ name: String, bot: String) async throws {
        try await liveHub().removeRoutine(bot: bot, routine: name)
    }

    /// What the bot remembers, its `MEMORY.md`. A read-only device may read it.
    func memory(of bot: String) async throws -> String {
        try await liveHub().memory(bot: bot)
    }

    func setMemory(_ text: String, of bot: String) async throws {
        try await liveHub().setMemory(bot: bot, text: text)
    }

    /// What every bot on this machine is told about the user, its `USER.md`.
    func userNotes() async throws -> String {
        try await liveHub().userNotes()
    }

    func setUserNotes(_ text: String) async throws {
        try await liveHub().setUserNotes(text: text)
    }

    /// Has the hub pack the bot into a zip archive written to `file`.
    /// `progress` hears bytes done and the total, on the main actor. A
    /// read-only device may export.
    func export(
        _ bot: String, to file: URL, progress: @escaping @MainActor @Sendable (UInt64, UInt64) -> Void
    ) async throws -> UInt64 {
        try await liveHub().exportBot(
            bot: bot, path: file.path, observer: TransferEvents(progress))
    }

    /// Sends the archive at `file` to the hub to make a bot from it.
    func importBot(
        from file: URL, name: String?, replace: Bool, trust: Bool,
        progress: @escaping @MainActor @Sendable (UInt64, UInt64) -> Void
    ) async throws -> ImportOutcome {
        try await liveHub().importBot(
            path: file.path, name: name, replace: replace, trust: trust,
            observer: TransferEvents(progress))
    }

    // MARK: - Roles

    /// Fetches the roles once per connection; they change only with the
    /// hub's files. Read-only devices may read them.
    func loadRoles() async throws {
        guard roles == nil else { return }
        roles = try await liveHub().roles()
    }

    func role(named name: String) -> BotRole? {
        roles?.first { $0.name == name }
    }

    /// Makes a bot from a role and has it do its first thing. The hub names
    /// it, titles it, and chooses its engine unless `engine` is given.
    func createBot(
        fromRole role: String, about: String?, routines: [String]?, engine: String?,
        model: String?
    ) async throws -> CreatedBot {
        try await liveHub().createBotFromRole(
            role: role, name: nil, title: nil, engine: engine, model: model, about: about,
            routines: routines, start: true)
    }

    // MARK: - Connectors

    /// The hub's catalogue as last fetched with `loadConnectors()`, which
    /// every change made from here fetches again; `nil` until then.
    /// Read-only devices may read it.
    func loadConnectors() async throws {
        let list = try await liveHub().connectors()
        if connectors != list { connectors = list }
    }

    func connector(named name: String) -> Connector? {
        connectors?.first { $0.name == name }
    }

    func addConnector(_ name: String) async throws {
        try await changeConnectors { try await $0.addConnector(connector: name) }
    }

    /// Stops a connector; with `forget` its keys and sign-in leave the vault.
    func removeConnector(_ name: String, forget: Bool) async throws {
        try await changeConnectors { try await $0.removeConnector(connector: name, forget: forget) }
    }

    /// Stores one of the connector's secrets in the hub's vault; it cannot
    /// be read back.
    func setConnectorSecret(_ secret: String, key: String, of name: String) async throws {
        try await changeConnectors {
            try await $0.setConnectorSecret(connector: name, key: key, secret: secret)
        }
    }

    /// Starts a sign-in in a browser: where to send the browser, and how it
    /// comes back.
    func signIn(_ name: String) async throws -> SignIn {
        try await liveHub().signIn(connector: name)
    }

    /// Hands the hub the address the browser ended on, from a browser that
    /// is not on the hub's machine.
    func finishSignIn(_ name: String, redirect: String) async throws {
        try await liveHub().finishSignIn(connector: name, redirect: redirect)
    }

    /// Waits as long as the user takes for the sign-in under way to end.
    func awaitSignIn(_ name: String) async throws {
        try await changeConnectors { try await $0.awaitSignIn(connector: name) }
    }

    /// Starts the connector and asks it for its tools. The first time may
    /// take minutes; the error is a sentence to show.
    func checkConnector(_ name: String) async throws {
        try await changeConnectors { try await $0.checkConnector(connector: name) }
    }

    /// The connectors a bot may use; `nil` for every one, now and later.
    func setBotConnectors(_ names: [String]?, of bot: String) async throws {
        try await liveHub().setBotConnectors(bot: bot, connectors: names)
    }

    /// Runs a change, then fetches the catalogue again, whether the change
    /// went through or not: a failed check also changes how one stands.
    private func changeConnectors(_ change: (Hub) async throws -> Void) async throws {
        let hub = try liveHub()
        do {
            try await change(hub)
        } catch {
            try? await loadConnectors()
            throw error
        }
        try? await loadConnectors()
    }

    private func liveHub() throws -> Hub {
        guard let hub else {
            throw HubError.Rejected(message: "This device is not paired with the machine.")
        }
        return hub
    }

    // MARK: - Hub events

    private func handle(_ event: HubEvents.Event) {
        var change = BlockedChange()
        switch event {
        case .status(.connecting):
            state = .connecting
        case .status(.connected):
            state = .connected
            reloadFollowedChats()
        case .status(.retrying(let reason)):
            state = .retrying(reason: reason)
        case .status(.rejected):
            change = stop(.rejected)
        case .status(.untrusted(let reason)):
            change = stop(.untrusted(reason: reason))
        case .machine(let machine):
            change = apply(machine)
        case .bots(let bots):
            if self.bots != bots { self.bots = bots }
            // A removed bot's conversation is gone with it.
            chats = chats.filter { name, _ in bots.contains { $0.name == name } }
        case .approvals(let approvals):
            apply(approvals)
        case .notice(let notice):
            onNotice?(notice)
        case .chatMessage(let bot, let message):
            chat(for: bot).apply(message)
        case .chatAnswered(let bot):
            onAnswered?(bot)
        case .callEnded(let reason):
            onCallEnded?(reason)
        case .chatCleared(let bot):
            chat(for: bot).clear()
            // The conversation starts over, and its numbers with it.
            seenSaid[bot] = nil
        case .chatSeen(let bot, let seq):
            onChatSeen?(bot, seq)
        case .noticesSeen(let ids):
            onNoticesSeen?(ids)
        case .relayChanged(let link):
            // Kept in place of the old link, so the next start goes there.
            try? PairingStore.save(link, for: id)
            hubRelay = try? pairingLinkRelay(link: link)
        }
        onChange?(change)
    }

    /// The client core has given up for good, so what it reported is gone.
    private func stop(_ state: State) -> BlockedChange {
        self.state = state
        hub = nil
        let ended = sessions.filter { $0.state == .blocked }.map(\.id)
        sessions = []
        bots = []
        chats = [:]
        sessionChats = [:]
        apply([])
        return BlockedChange(ended: ended)
    }

    private func apply(_ approvals: [Approval]) {
        let added = approvals.filter { new in !self.approvals.contains { $0.id == new.id } }
        let removed = self.approvals.map(\.id).filter { id in !approvals.contains { $0.id == id } }
        if self.approvals != approvals { self.approvals = approvals }
        if !added.isEmpty || !removed.isEmpty { onApprovals?(added, removed) }
    }

    /// What was said while the connection was down is only in the history;
    /// a followed session is followed only as long as its connection lasts.
    private func reloadFollowedChats() {
        for (bot, chat) in chats where chat.followed {
            Task { await loadHistory(for: bot) }
        }
        for (session, chat) in sessionChats where chat.followed {
            Task { await follow(session: session) }
        }
    }

    private func apply(_ machine: Machine) -> BlockedChange {
        // Assigning notifies observers even when nothing changed, and hubs
        // repeat snapshots; only real changes should redraw the sidebar.
        if hubName != machine.name { hubName = machine.name }
        if herdrOnline != machine.online { herdrOnline = machine.online }
        if control != machine.control { control = machine.control }
        if herdrSocket != machine.herdrSocket { herdrSocket = machine.herdrSocket }
        if sessions != machine.sessions { sessions = machine.sessions }
        // While herdr is down the hub reports no sessions. Keeping the last
        // statuses avoids announcing every blocked session again when it
        // comes back.
        guard machine.online else { return BlockedChange() }

        let statuses = Dictionary(
            machine.sessions.map { ($0.id, $0.state) }, uniquingKeysWith: { first, _ in first })
        defer { knownStatuses = statuses }
        // The first update is the baseline: what is already blocked shows in
        // the inbox without a notification.
        guard let knownStatuses else { return BlockedChange() }
        return BlockedChange(
            began: machine.sessions.filter {
                $0.state == .blocked && knownStatuses[$0.id] != .blocked
            },
            ended: knownStatuses.compactMap { id, status in
                status == .blocked && statuses[id] != .blocked ? id : nil
            })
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
        case chatAnswered(String)
        case callEnded(String?)
        case chatCleared(String)
        case chatSeen(String, UInt64)
        case noticesSeen([UInt64])
        /// The hub moved to the relay this pairing link names.
        case relayChanged(String)
    }

    private let callAudio: Guarded<CallAudio?>
    private let deliver: @MainActor @Sendable (Event) -> Void

    init(callAudio: Guarded<CallAudio?>, deliver: @escaping @MainActor @Sendable (Event) -> Void) {
        self.callAudio = callAudio
        self.deliver = deliver
    }

    func statusChanged(status: Status) {
        post(.status(status))
    }

    func machineChanged(machine: Machine) {
        post(.machine(machine))
    }

    func botsChanged(bots: [Bot]) {
        post(.bots(bots))
    }

    func approvalsChanged(approvals: [Approval]) {
        post(.approvals(approvals))
    }

    func notice(notice: Notice) {
        post(.notice(notice))
    }

    func chatMessage(bot: String, message: ChatMessage) {
        post(.chatMessage(bot, message))
    }

    func chatAnswered(bot: String, seq: UInt64) {
        post(.chatAnswered(bot))
    }

    func chatCleared(bot: String) {
        post(.chatCleared(bot))
    }

    // Sound does not wait for the main queue.
    func callAudio(audio: Data) {
        callAudio.withLock { $0 }?.play(audio)
    }

    func callInterrupted() {
        callAudio.withLock { $0 }?.flush()
    }

    func callEnded(reason: String?) {
        post(.callEnded(reason))
    }

    func chatSeen(bot: String, seq: UInt64) {
        post(.chatSeen(bot, seq))
    }

    func noticesSeen(notices: [UInt64]) {
        post(.noticesSeen(notices))
    }

    func relayChanged(link: String) {
        post(.relayChanged(link))
    }

    private func post(_ event: Event) {
        // The main queue is serial, which keeps events in the hub's order.
        DispatchQueue.main.async { [deliver] in
            MainActor.assumeIsolated { deliver(event) }
        }
    }
}

/// Hears one followed session's conversation on the client core's threads
/// and replays it, in order, on the main actor.
private final class SessionChatEvents: SessionChatListener {
    enum Event: Sendable {
        case message(ChatMessage)
        case cleared
    }

    private let deliver: @MainActor @Sendable (Event) -> Void

    init(deliver: @escaping @MainActor @Sendable (Event) -> Void) {
        self.deliver = deliver
    }

    func message(message: ChatMessage) {
        post(.message(message))
    }

    func cleared() {
        post(.cleared)
    }

    private func post(_ event: Event) {
        // The same serial queue as the hub's other events, so a message
        // never overtakes the history it follows.
        DispatchQueue.main.async { [deliver] in
            MainActor.assumeIsolated { deliver(event) }
        }
    }
}

enum HubAddress {
    /// Whether a `host:port` hub address names this machine itself.
    static func isLoopback(_ address: String) -> Bool {
        var host = address
        if let colon = host.lastIndex(of: ":") {
            host = String(host[..<colon])
        }
        host = host.trimmingCharacters(in: CharacterSet(charactersIn: "[]"))
        if host.lowercased() == "localhost" { return true }

        var v4 = in_addr()
        if inet_pton(AF_INET, host, &v4) == 1 {
            // 127.0.0.0/8; the address is in network byte order.
            return UInt32(bigEndian: v4.s_addr) >> 24 == 127
        }
        var v6 = in6_addr()
        if inet_pton(AF_INET6, host, &v6) == 1 {
            var loopback = in6addr_loopback
            return memcmp(&v6, &loopback, MemoryLayout<in6_addr>.size) == 0
        }
        return false
    }
}

/// Hears how far an export or import got, on the client core's threads,
/// and passes it on to the main actor.
private final class TransferEvents: TransferObserver {
    private let deliver: @MainActor @Sendable (UInt64, UInt64) -> Void

    init(_ deliver: @escaping @MainActor @Sendable (UInt64, UInt64) -> Void) {
        self.deliver = deliver
    }

    func progress(done: UInt64, total: UInt64) {
        DispatchQueue.main.async { [deliver] in
            MainActor.assumeIsolated { deliver(done, total) }
        }
    }
}
