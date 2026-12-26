import Foundation
import MphantFFI

extension ChatMessage {
    /// What the step did, in the harness's word for it.
    var stepTitle: String { step?.title ?? text }

    /// The icon of the kind of thing it was.
    var stepSymbol: Symbol { Symbol(rawValue: stepIcon(kind: step?.kind ?? .tool)) ?? .plug }

    /// How long it took, e.g. `12 s`.
    var stepTook: String? {
        step?.tookMs.map { durationText(ms: $0, japanese: speaksJapanese) }
    }
}

/// Which steps the Execution page lists.
enum StepFilter: CaseIterable {
    case all, run, edit, read
    case search, web, agent, other

    /// Those with a chip of their own; the others are in its menu.
    static let shown: [StepFilter] = [.all, .run, .edit, .read]
    static let more: [StepFilter] = [.search, .web, .agent, .other]

    var title: String {
        switch self {
        case .all: String(localized: "All")
        case .run: String(localized: "Ran")
        case .edit: String(localized: "Edited")
        case .read: String(localized: "Read")
        case .search: String(localized: "Searched")
        case .web: String(localized: "Web")
        case .agent: String(localized: "Agents")
        case .other: String(localized: "Other")
        }
    }

    var symbol: Symbol? {
        switch self {
        case .all: nil
        case .run: .terminal
        case .edit: .filePen
        case .read: .fileText
        case .search: .search
        case .web: .globe
        case .agent: .bot
        case .other: .plug
        }
    }

    func admits(_ kind: StepKind) -> Bool {
        switch self {
        case .all: true
        case .run: kind == .run
        case .edit: kind == .edit
        case .read: kind == .read
        case .search: kind == .search
        case .web: kind == .web
        case .agent: kind == .agent
        case .other: [.plan, .ask, .compact, .tool].contains(kind)
        }
    }
}

/// What an agent did between two things the user said.
struct ExecutionTurn: Identifiable, Equatable {
    /// The number of the message it began with, or of its first step.
    let id: UInt64
    /// What the user said, or the names of the files sent without a word;
    /// `nil` for what ran before that.
    let said: String?
    let at: Date
    /// The newest first.
    let steps: [ChatMessage]

    /// The turns with steps that `filter` admits, the newest first.
    static func grouping(_ messages: [ChatMessage], by filter: StepFilter) -> [ExecutionTurn] {
        var turns: [ExecutionTurn] = []
        var began: ChatMessage?
        var steps: [ChatMessage] = []
        func close() {
            guard let first = steps.first else { return }
            let start = began ?? first
            turns.append(
                ExecutionTurn(
                    id: start.seq,
                    said: began.map {
                        $0.text.isEmpty ? $0.files.map(\.name).joined(separator: ", ") : $0.text
                    },
                    at: Date(timeIntervalSince1970: TimeInterval(start.at)),
                    steps: steps.reversed()))
        }
        for message in messages {
            if message.role == .user {
                close()
                (began, steps) = (message, [])
            } else if message.role == .action, filter.admits(message.step?.kind ?? .tool) {
                steps.append(message)
            }
        }
        close()
        return turns.reversed()
    }
}
