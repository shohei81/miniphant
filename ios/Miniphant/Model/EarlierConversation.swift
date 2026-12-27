import Foundation
import HubSession
import MphantFFI

extension HubSession {
    /// Whether it can say which conversations its agents kept, and go on with
    /// one.
    var listsConversations: Bool { control && state == .connected && hubProtocol >= 19 }
    /// Whether it can also say in which of them something was said.
    var searchesConversations: Bool { listsConversations && hubProtocol >= 21 }
}

/// A conversation an agent kept on one of the machines.
struct EarlierConversation: Identifiable, Equatable {
    struct ID: Hashable {
        let machine: UUID
        let agent: String
        let conversation: String
    }

    let machine: UUID
    let conversation: Conversation

    var id: ID {
        ID(machine: machine, agent: conversation.agent, conversation: conversation.id)
    }

    func matches(_ query: String) -> Bool {
        hasWords(
            query,
            in: [
                conversation.title, conversation.cwd, conversation.agent,
                agentTitle(conversation.agent),
            ])
    }

    /// What to look for in what was said; `nil` while it is too little.
    static func sought(in query: String) -> String? {
        let words = query.trimmingCharacters(in: .whitespacesAndNewlines)
        return words.count < 3 ? nil : words
    }
}

/// One in which something was said.
struct SaidInConversation: Identifiable {
    let earlier: EarlierConversation
    /// The line it was said in.
    let text: String

    var id: EarlierConversation.ID { earlier.id }

    /// The line from shortly before `words` on, so that they are in view.
    func text(around words: String) -> String {
        guard let found = text.range(of: words, options: .caseInsensitive),
            let start = text.index(found.lowerBound, offsetBy: -24, limitedBy: text.startIndex),
            start > text.startIndex
        else { return text }
        return "…" + text[start...].drop(while: \.isWhitespace)
    }

    /// Those of `found` that `titled` does not have already, the one used
    /// last first.
    static func beside(
        _ titled: [EarlierConversation], among found: [SaidInConversation]
    ) -> [SaidInConversation] {
        let there = Set(titled.map(\.id))
        return found.filter { !there.contains($0.id) }
            .sorted { $0.earlier.conversation.usedAt > $1.earlier.conversation.usedAt }
    }
}
