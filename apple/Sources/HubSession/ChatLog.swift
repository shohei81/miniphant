import Foundation
import MphantFFI
import Observation

/// A session's conversation as far as this device has seen it: the end of
/// the hub's history with live messages applied on top, in `seq` order.
@MainActor
@Observable
public final class ChatLog {
    public private(set) var messages: [ChatMessage] = []
    /// False until the conversation arrived, so an empty chat is not shown too
    /// early.
    public private(set) var loaded = false
    /// Why the last history request failed, in the hub's words.
    public private(set) var failure: String?
    /// The connection its history was last asked for on, as `HubSession`
    /// counts them; `nil` until the chat is opened. It is fetched again on
    /// every reconnect.
    @ObservationIgnored var askedOn: Int?
    /// Live messages that arrived while a history request was under way.
    @ObservationIgnored private var arrivedWhileLoading: [ChatMessage]?
    /// The messages were to be forgotten since that request, so its history
    /// is out of date.
    @ObservationIgnored private var clearedWhileLoading = false
    /// What the hub sends again after it had the messages forgotten, until
    /// it is all here.
    @ObservationIgnored private var again: ChatLog?
    @ObservationIgnored private var settling: Task<Void, Never>?

    /// What to show for something the user said.
    @ObservationIgnored private let said: (String) -> String

    public init(said: @escaping (String) -> String = { $0 }) {
        self.said = said
    }

    /// The newest thing the agent itself said, or what ended its turn.
    public var lastReply: ChatMessage? {
        messages.last { $0.role == .agent || $0.role == .problem }
    }

    /// A live message: new, or replacing the one with the same `seq`.
    public func apply(_ message: ChatMessage) {
        let message = shown(message)
        arrivedWhileLoading?.append(message)
        guard let again else { return put(message) }
        again.put(message)
        settle()
    }

    /// The messages are to be forgotten. Those that stay in the conversation
    /// arrive again one by one, so the old ones are shown until they are in:
    /// no list stands empty in between.
    public func clear() {
        clearedWhileLoading = arrivedWhileLoading != nil
        again = ChatLog()
        settle()
    }

    /// Shows what came again once nothing more has for a moment.
    private func settle() {
        settling?.cancel()
        settling = Task { [weak self] in
            try? await Task.sleep(for: .milliseconds(60))
            guard !Task.isCancelled, let self, let again = self.again else { return }
            self.again = nil
            self.messages = again.messages
            self.loaded = true
        }
    }

    public func beginLoading() {
        arrivedWhileLoading = []
        clearedWhileLoading = false
        failure = nil
    }

    public func finishLoading(_ history: [ChatMessage]) {
        defer { arrivedWhileLoading = nil }
        // What came again stands, or is about to.
        guard !clearedWhileLoading else { return }
        again = nil
        messages = history.map(shown)
        // A live message may be older than the history that crossed it on
        // the way; it must not take back text the history already has.
        for message in arrivedWhileLoading ?? [] {
            if let known = messages.first(where: { $0.seq == message.seq }),
                (known.done && !message.done)
                    || (known.done == message.done && known.text.count > message.text.count)
            {
                continue
            }
            put(message)
        }
        loaded = true
    }

    public func failLoading(_ reason: String) {
        arrivedWhileLoading = nil
        failure = reason
    }

    private func shown(_ message: ChatMessage) -> ChatMessage {
        guard message.role == .user else { return message }
        var message = message
        message.text = said(message.text)
        return message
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
