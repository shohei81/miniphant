import MphantFFI
import Observation

/// One bot's conversation as far as this device has seen it: the end of the
/// hub's history with live messages applied on top, in `seq` order.
@MainActor
@Observable
public final class ChatLog {
    public private(set) var messages: [ChatMessage] = []
    /// False until a history arrived, so an empty chat is not shown too early.
    public private(set) var loaded = false
    /// Why the last history request failed, in the hub's words.
    public private(set) var failure: String?
    /// True once the chat was opened: its history is fetched again on every
    /// reconnect.
    @ObservationIgnored public var followed = false
    /// Live messages that arrived while a history request was under way.
    @ObservationIgnored private var arrivedWhileLoading: [ChatMessage]?
    /// Problems whose fix was applied on this device since they were shown:
    /// the key was stored, or the bot got another engine. Trying again can
    /// work now, whatever the hub said when it wrote them.
    public private(set) var fixed: Set<UInt64> = []

    public init() {}

    /// The newest thing the bot itself said, or why it could not answer.
    public var lastReply: ChatMessage? {
        messages.last { $0.role == .bot || $0.role == .problem }
    }

    /// A live message: new, or replacing the one with the same `seq`.
    public func apply(_ message: ChatMessage) {
        arrivedWhileLoading?.append(message)
        put(message)
    }

    public func clear() {
        messages = []
        fixed = []
        if arrivedWhileLoading != nil { arrivedWhileLoading = [] }
    }

    /// A key was stored under `secret`: what failed for want of it can be
    /// tried again.
    public func keyStored(_ secret: String) {
        markFixed { $0.fix == .addKey && $0.secret == secret }
    }

    /// The bot was given another engine or model.
    public func engineChanged() {
        markFixed { $0.fix == .changeEngine }
    }

    private func markFixed(where applies: (Problem) -> Bool) {
        let seqs = messages.filter { $0.problem.map(applies) == true }.map(\.seq)
        if !fixed.isSuperset(of: seqs) { fixed.formUnion(seqs) }
    }

    public func beginLoading() {
        arrivedWhileLoading = []
    }

    public func finishLoading(_ history: [ChatMessage]) {
        messages = history
        // A live message may be older than the history that crossed it on
        // the way; it must not take back text the history already has.
        for message in arrivedWhileLoading ?? [] {
            if let known = messages.first(where: { $0.seq == message.seq }),
                (known.done && !message.done) || known.text.count > message.text.count
            {
                continue
            }
            put(message)
        }
        arrivedWhileLoading = nil
        loaded = true
        failure = nil
    }

    public func failLoading(_ reason: String) {
        arrivedWhileLoading = nil
        failure = reason
    }

    private func put(_ message: ChatMessage) {
        if let index = messages.lastIndex(where: { $0.seq == message.seq }) {
            messages[index] = message
        } else if let next = messages.firstIndex(where: { $0.seq > message.seq }) {
            messages.insert(message, at: next)
        } else {
            messages.append(message)
        }
    }
}
