import Foundation
import HubSession
import MphantFFI
import Testing

@testable import Miniphant

/// A terminal's pipe that only keeps what the app asks of it.
final class AskedPipe: TerminalPipe {
    let claimed = Guarded<[ScreenSize]>([])
    let followed = Guarded<[Bool]>([])

    init() { super.init(noHandle: .init()) }

    required init(unsafeFromHandle handle: UInt64) {
        fatalError("AskedPipe is made by the tests")
    }

    override func path() -> String { "/nowhere" }
    override func setDark(dark: Bool) {}
    override func setFollows(follows: Bool) { followed.withLock { $0.append(follows) } }
    override func claim(cols: UInt16, rows: UInt16) {
        claimed.withLock { $0.append(ScreenSize(cols: cols, rows: rows)) }
    }
}

/// Behind a conversation the terminal is left as it is found. Only one too
/// small for the agent is made larger, and once.
@MainActor
@Test func aTerminalNobodySeesKeepsItsSize() async throws {
    let pipe = AskedPipe()
    var hears: (any TerminalPipeListener)?
    let terminal = SessionTerminal(
        control: true, cell: CGSize(width: 8, height: 16), follows: false
    ) {
        hears = $0
        return pipe
    }
    func said(_ cols: UInt16, _ rows: UInt16) async throws {
        hears?.state(
            state: TerminalState(cols: cols, rows: rows, typing: .insert, input: nil, agent: nil))
        try await wait { terminal.state?.cols == cols && terminal.state?.rows == rows }
    }
    try await said(120, 50)
    #expect(pipe.claimed.withLock { $0 }.isEmpty)
    try await said(50, 20)
    try await said(50, 20)
    terminal.takeBack()
    #expect(pipe.claimed.withLock { $0 } == [unseenSize(has: ScreenSize(cols: 50, rows: 20))])
    terminal.setFollows(true)
    terminal.setFollows(true)
    #expect(pipe.followed.withLock { $0 } == [true])
    terminal.close()
}

@MainActor
private func wait(until isSo: () -> Bool) async throws {
    for _ in 0..<200 where !isSo() { try await Task.sleep(for: .milliseconds(10)) }
}
