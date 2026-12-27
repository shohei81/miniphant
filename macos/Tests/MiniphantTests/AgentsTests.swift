import Foundation
import MphantFFI
import Testing

@testable import HubSession
@testable import Miniphant

/// A hub that sets an agent up once the test says how that went.
private final class SlowHub: Hub, @unchecked Sendable {
    private let asked = Guarded<[String: CheckedContinuation<OpenedSession, any Error>]>([:])
    private let ended = Guarded<[String]>([])

    var closed: [String] { ended.withLock { $0 } }

    func isAsked(for harness: String) -> Bool { asked.withLock { $0[harness] != nil } }

    func answer(_ harness: String, _ answer: Result<String, any Error>) {
        asked.withLock { $0.removeValue(forKey: harness) }?
            .resume(with: answer.map { OpenedSession(session: $0, unsent: nil) })
    }

    override func setUpAgent(harness: String, step: SetUpStep, viewport: Viewport?) async throws
        -> OpenedSession
    {
        try await withCheckedThrowingContinuation { answer in
            asked.withLock { $0[harness] = answer }
        }
    }

    override func closeSession(session: String, removeWorktree: Bool = false) async throws {
        ended.withLock { $0.append(session) }
    }

    override func terminalPipe(
        session: String, dark: Bool, follows: Bool, listener: TerminalPipeListener
    ) throws -> TerminalPipe {
        throw HubError.Closed(message: "No terminal here.")
    }
}

@MainActor
private func machine(_ hub: Hub) throws -> HubSession {
    let machine = HubSession(
        id: UUID(), customName: nil, login: nil, device: Device(noHandle: .init()),
        delegate: MacSession())
    let code = String(repeating: "00", count: 32)
    try machine.connect(login: "mphant://127.0.0.1:1/mph1.\(code).\(code)", host: nil) {
        throw HubError.Closed(message: "Not checked here.")
    } dial: { _ in
        hub
    }
    return machine
}

/// Returns once it is so, or gives up after a few seconds.
@MainActor
private func wait(until isSo: () -> Bool) async throws {
    for _ in 0..<200 where !isSo() { try await Task.sleep(for: .milliseconds(10)) }
}

@MainActor
@Test(arguments: [true, false])
func anAgentPutAwayStaysOutOfTheNextOnesSetUp(opens: Bool) async throws {
    let hub = SlowHub(noHandle: .init())
    let machine = try machine(hub)
    let agents = Agents()
    agents.setUp("claude", title: "Claude Code", .install, on: machine)
    try await wait(until: { hub.isAsked(for: "claude") })
    agents.closeSetUp(on: machine)
    agents.setUp("codex", title: "Codex", .install, on: machine)
    try await wait(until: { hub.isAsked(for: "codex") })

    hub.answer("claude", opens ? .success("1") : .failure(HubError.Closed(message: "Gone.")))
    try await wait(until: { !hub.closed.isEmpty || !opens })
    hub.answer("codex", .success("2"))
    try await wait(until: { agents.setUp?.session != nil })

    #expect(agents.setUp?.harness == "codex")
    #expect(agents.setUp?.session == SessionRef(machine: machine.id, session: "2"))
    #expect(agents.setUp?.problem == nil)
    #expect(hub.closed == (opens ? ["1"] : []))
}
