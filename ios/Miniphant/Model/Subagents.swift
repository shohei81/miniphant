import Foundation
import HubSession
import MphantFFI
import Observation

/// The agents that a session's agent started, as its screens show them.
@MainActor
@Observable
final class Subagents {
    /// The latest first; `nil` until the hub said it.
    private(set) var all: [Subagent]?
    private(set) var problem: String?

    /// Asks for them, and again and again while one is at work. Runs as long
    /// as they are on show.
    func watch(_ ask: () async throws -> [Subagent]) async {
        while !Task.isCancelled {
            do {
                let now = try await ask()
                if all != now { all = now }
                problem = nil
            } catch {
                if !Task.isCancelled { problem = error.userMessage }
            }
            guard all?.contains(where: { $0.status == .working }) == true else { return }
            try? await Task.sleep(for: .seconds(2))
        }
    }

    func named(_ id: String) -> Subagent? { all?.first { $0.id == id } }
}

/// A subagent and how many steps below the session's own agent it stands.
struct SubagentBranch: Identifiable, Equatable {
    let subagent: Subagent
    let depth: Int

    var id: String { subagent.id }

    /// The subagents, given the latest first, as a tree: each above those it
    /// started, and before the others where it or one below it is at work.
    /// One whose own agent is not among them stands at the top.
    static func tree(of all: [Subagent]) -> [SubagentBranch] {
        let ids = Set(all.map(\.id))
        let below = Dictionary(grouping: all) { one in
            one.parent.flatMap { ids.contains($0) ? $0 : nil }
        }
        /// Those below `parent`, and whether one of them is at work.
        func branches(_ parent: String?, _ depth: Int) -> (all: [SubagentBranch], works: Bool) {
            let each = (below[parent] ?? []).map { one in
                let under = branches(one.id, depth + 1)
                return (
                    all: [SubagentBranch(subagent: one, depth: depth)] + under.all,
                    works: one.status == .working || under.works
                )
            }
            let sorted = each.filter(\.works) + each.filter { !$0.works }
            return (sorted.flatMap(\.all), each.contains(where: \.works))
        }
        return branches(nil, 0).all
    }
}

extension Subagent {
    /// What it is to do, else what kind of agent it is.
    var name: String {
        title.isEmpty ? role ?? String(localized: "Subagent") : title
    }

    /// What kind of agent it is, where its name does not say it.
    var kind: String? { title.isEmpty ? nil : role }

    /// What kind of agent it is and what it does now, or did last.
    var detail: String {
        let doing = step.map { step in
            [step.title, step.target?.split(separator: "\n").first.map(String.init)]
                .compactMap { $0 }.joined(separator: " ")
        }
        return [kind, doing].compactMap { $0 }.joined(separator: " · ")
    }

    /// How long it worked, or has worked by `now`; `nil` when nothing tells.
    func took(now: Date) -> String? {
        guard let startedAt else { return nil }
        guard let end = endedAt ?? (status == .working ? UInt64(now.timeIntervalSince1970) : nil)
        else { return nil }
        return durationText(
            ms: (end > startedAt ? end - startedAt : 0) * 1000, japanese: speaksJapanese)
    }
}

extension Session {
    /// The agent's own turn runs, not only those of its subagents: they are
    /// not stopped with it. Only its screen tells the two apart.
    func isInTurn(_ state: TerminalState?) -> Bool {
        status == .working && (subagents == 0 || state?.agent?.activity != nil)
    }
}
