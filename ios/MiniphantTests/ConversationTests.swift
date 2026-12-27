import Foundation
import MphantFFI
import Testing

@testable import Miniphant

private func said(_ seq: UInt64, _ text: String, by role: ChatRole = .user) -> ChatMessage {
    ChatMessage(seq: seq, at: Int64(seq) * 10, role: role, text: text, done: true, failed: false, step: nil)
}

private func step(_ seq: UInt64, _ kind: StepKind) -> ChatMessage {
    var message = said(seq, "\(kind) \(seq)", by: .action)
    message.step = Step(
        kind: kind, title: "\(kind)", target: nil, added: nil, removed: nil, tookMs: nil)
    return message
}

struct ExecutionTurnTests {
    private let messages = [
        step(1, .read), said(2, "go"), step(3, .run), said(4, "ok", by: .agent), step(5, .edit),
        said(6, "thanks"), said(7, "you're welcome", by: .agent), said(8, "more"), step(9, .run),
    ]

    @Test func theNewestTurnAndItsNewestStepComeFirst() {
        let turns = ExecutionTurn.grouping(messages, by: .all)
        // `thanks` was followed by no step.
        #expect(turns.map(\.said) == ["more", "go", nil])
        #expect(turns.map { $0.steps.map(\.seq) } == [[9], [5, 3], [1]])
    }

    @Test func aFilterDropsTurnsWithNothingLeft() {
        #expect(ExecutionTurn.grouping(messages, by: .edit).map(\.said) == ["go"])
        #expect(ExecutionTurn.grouping(messages, by: .web).isEmpty)
    }

    @Test func everyKindOfStepHasAFilter() {
        let kinds: [StepKind] = [
            .run, .edit, .read, .search, .web, .agent, .plan, .ask, .compact, .tool,
        ]
        let filters = StepFilter.allCases.filter { $0 != .all }
        for kind in kinds {
            #expect(filters.count { $0.admits(kind) } == 1, "\(kind)")
        }
    }
}

@MainActor
struct GroupingTests {
    /// Turns with a question, steps and an answer each, the last answer still
    /// being written.
    private var messages: [ChatMessage] {
        var messages = (0..<1000).map { index in
            let seq = UInt64(index)
            return switch index % 5 {
            case 0: said(seq, "go on")
            case 4: said(seq, "Done.", by: .agent)
            default: step(seq, .run)
            }
        }
        messages[999].done = false
        return messages
    }

    private func shown(_ entries: [ChatEntry]) -> [String] {
        entries.map { entry in
            let texts = entry.messages.map(\.text).joined(separator: "|")
            return if case .folded(_, let summary) = entry { "\(summary): \(texts)" } else { texts }
        }
    }

    @Test func aGrowingAnswerGroupsNothingAnew() {
        var (messages, looked) = (messages, 0)
        let grouping = Grouping { messages, running in
            looked += messages.count
            return ChatEntry.grouping(messages, running: running)
        }
        for word in 0..<200 {
            messages[999].text += " word \(word)"
            let entries = grouping.entries(messages, running: true)
            #expect(entries.last?.messages == [messages[999]])
        }
        #expect(looked == 1000)
        #expect(
            shown(grouping.entries(messages, running: true))
                == shown(ChatEntry.grouping(messages, running: true)))
    }

    @Test func anythingElseDoes() {
        var messages = messages
        let grouping = Grouping()
        func isRight(running: Bool = true) -> Bool {
            shown(grouping.entries(messages, running: running))
                == shown(ChatEntry.grouping(messages, running: running))
        }
        #expect(isRight())
        messages[999].done = true
        #expect(isRight())
        #expect(isRight(running: false))
        messages[997].step?.kind = .read
        #expect(isRight(running: false))
        messages[996].at -= 60
        #expect(isRight(running: false))
        messages.append(said(1000, "thanks"))
        #expect(isRight(running: false))
        messages.removeSubrange(0..<500)
        #expect(isRight(running: false))
        // As many, but others.
        messages = messages.map { said($0.seq + 1, $0.text) }
        #expect(isRight(running: false))
    }
}

struct AnswersInConversationTests {
    @Test func anAnswerStandsBeforeWhatCameAfterIt() {
        let yes = Choice(label: "Yes", detail: nil, kind: .allow, keys: ["1"], writes: false)
        let question = Question(
            kind: .approval, title: nil, text: "", code: "npm install\nls", choices: [yes], seen: "x")
        let answer = Answer(
            yes, own: nil, to: question, at: Date(timeIntervalSince1970: 25))
        #expect(answer.text.hasSuffix("npm install"))
        let entries = [said(1, "a"), said(2, "b"), said(3, "c")].map(ChatEntry.message)
        #expect(
            ChatEntry.with([answer], in: entries).map(\.id) == [
                .message(1), .message(2), .answer(answer.id), .message(3),
            ])
    }
}
