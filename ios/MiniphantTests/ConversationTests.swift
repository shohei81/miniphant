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
