import Foundation
import MphantFFI
import Testing

@testable import Miniphant

struct SubagentTests {
    private func one(
        _ id: String, _ status: SubagentStatus = .done, under parent: String? = nil,
        from start: UInt64? = nil, to end: UInt64? = nil
    ) -> Subagent {
        Subagent(
            id: id, title: "", role: nil, status: status, step: nil, startedAt: start, endedAt: end,
            parent: parent, chat: true)
    }

    private func tree(_ all: [Subagent]) -> [String] {
        SubagentBranch.tree(of: all).map { String(repeating: " ", count: $0.depth) + $0.id }
    }

    @Test func eachStandsUnderTheOneThatStartedIt() {
        #expect(
            tree([one("c", under: "a"), one("b"), one("d", under: "c"), one("a")])
                == ["b", "a", " c", "  d"])
        // Its own agent is not among the ones the hub lists.
        #expect(tree([one("b", under: "gone"), one("a")]) == ["b", "a"])
        #expect(tree([]).isEmpty)
    }

    @Test func thoseAtWorkComeFirstWithAllAboveThem() {
        let all = [
            one("d"), one("c", .unknown), one("a2", .working, under: "a"), one("a3", under: "a"),
            one("a1", under: "a"), one("b", .working), one("a", .failed),
        ]
        #expect(tree(all) == ["b", "a", " a2", " a3", " a1", "d", "c"])
    }

    @Test func onlyOneAtWorkGoesOnTakingTime() {
        let now = Date(timeIntervalSince1970: 100)
        #expect(one("a", .working, from: 58).took(now: now) == durationText(ms: 42000, japanese: false))
        #expect(one("a", from: 58, to: 61).took(now: now) == durationText(ms: 3000, japanese: false))
        #expect(one("a", .unknown, from: 58).took(now: now) == nil)
        #expect(one("a", .working).took(now: now) == nil)
    }

    @Test func onlyTheAgentsOwnTurnIsStopped() {
        var session = Session(
            id: "3", agent: "claude", name: "web", status: .working, title: nil, cwd: nil,
            chat: true, repo: nil, branch: nil, activeAt: nil, changes: nil)
        func screen(_ activity: String?) -> TerminalState {
            TerminalState(
                cols: 80, rows: 24, typing: .plain, input: nil,
                agent: AgentField(text: "", about: [], activity: activity))
        }
        #expect(session.isInTurn(nil) && session.isInTurn(screen(nil)))
        session.subagents = 2
        #expect(!session.isInTurn(nil) && !session.isInTurn(screen(nil)))
        #expect(session.isInTurn(screen("Thinking")))
        session.status = .idle
        #expect(!session.isInTurn(screen("Thinking")))
    }
}
