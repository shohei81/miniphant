import Foundation
import HubSession
import MphantFFI

/// A message that left the composer, until the conversation has it.
@MainActor
struct Outgoing: Identifiable {
    enum Progress: Equatable {
        /// Nothing was heard of it yet.
        case new
        /// It has not gone out.
        case waits
        case sent
        /// The agent took it, then.
        case answered(Date)
    }

    /// The key it goes by at the hub.
    let id: UInt64
    let text: String
    let files: [Attachment]
    var progress = Progress.new
    /// The user's last message in the conversation when it went out; unknown
    /// of one that waited: messages are numbered anew with each connection.
    var after: UInt64?

    /// What the agent is told.
    var message: String { Draft.message(text, paths: files.compactMap(\.path)) }

    var isAnswered: Bool { if case .answered = progress { true } else { false } }
    var wentOut: Bool { progress == .sent || isAnswered }

    /// What becomes of it, as the prompts say that are not answered yet.
    mutating func hear(_ prompts: [WaitingPrompt], after last: UInt64) {
        if let prompt = prompts.first(where: { $0.key == id }) {
            if prompt.sent, progress == .new { after = last }
            progress = prompt.sent ? .sent : .waits
        } else if progress != .new, !isAnswered {
            progress = .answered(.now)
        }
    }

    /// Those the conversation does not have: each message of the user in it
    /// stands for the first one sent before it. One the agent took nowhere
    /// goes once it is at rest.
    static func missing(
        _ all: [Outgoing], in messages: [ChatMessage], working: Bool, now: Date = .now
    ) -> [Outgoing] {
        let first = all.lazy.filter(\.wentOut).compactMap(\.after).first
        var arrived =
            first.map { first in
                messages.count { $0.role == .user && $0.seq > first }
            } ?? 0
        return all.filter { one in
            guard one.wentOut else { return true }
            // Commands never show up among the messages.
            guard one.after != nil, !one.isCommand else { return !one.isAnswered }
            arrived -= 1
            guard arrived < 0 else { return false }
            guard case .answered(let at) = one.progress else { return true }
            return working || now.timeIntervalSince(at) < Self.patience
        }
    }

    /// How long an agent at rest may take to write a message down.
    static let patience: TimeInterval = 3

    private var isCommand: Bool {
        message.hasPrefix("/") && files.isEmpty || message.hasPrefix("!")
    }
}

/// What is kept of a draft over the end of the app.
struct KeptDraft: Codable, Equatable {
    var text = ""
    /// The messages that wait for the connection, in order.
    var waiting: [String] = []
    /// The first of them went out, and nobody knows whether it arrived.
    var unsure = false
    /// Some of it was sent; absent in what older versions kept.
    var cameBack: Bool?

    var isEmpty: Bool { text.isEmpty && waiting.isEmpty }
}

extension Unsent {
    /// Why it was not sent, in a sentence.
    var sentence: String {
        switch self {
        case .refused(let reason): reason
        case .late: String(localized: "Send it now? It waited for an hour.")
        case .unknown:
            String(
                localized:
                    "Look whether the agent has it before you send it again. The connection broke off."
            )
        }
    }
}
