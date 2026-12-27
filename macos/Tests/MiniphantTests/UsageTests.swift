import Foundation
import MphantFFI
import Testing

@testable import HubSession
@testable import Miniphant

/// A hub that counts how often it is asked for its usage.
private final class CountingHub: Hub, @unchecked Sendable {
    private let count = Guarded(0)

    var asked: Int { count.withLock { $0 } }

    override func usage() async throws -> [EngineUsage] {
        count.withLock { $0 += 1 }
        return []
    }

    override func route() -> Route? { nil }
    override func devices() async throws -> [DeviceInfo] { [] }
}

/// A machine that is connected to such a hub.
@MainActor
private func connected() async throws -> (CountingHub, HubSession) {
    let hub = CountingHub(noHandle: .init())
    let machine = HubSession(
        id: UUID(), customName: nil, login: nil, device: Device(noHandle: .init()),
        delegate: MacSession())
    let code = String(repeating: "00", count: 32)
    var observer: (any HubObserver)?
    try machine.connect(login: "mphant://127.0.0.1:1/mph1.\(code).\(code)", host: nil) {
        throw HubError.Closed(message: "Not checked here.")
    } dial: {
        observer = $0
        return hub
    }
    observer?.statusChanged(status: .connected)
    try await wait { machine.state == .connected }
    return (hub, machine)
}

/// Returns once it is so, or gives up after a few seconds.
@MainActor
private func wait(until isSo: () -> Bool) async throws {
    for _ in 0..<200 where !isSo() { try await Task.sleep(for: .milliseconds(10)) }
}

@MainActor
@Test func aMachineIsAskedForItsUsageOnceAnIntervalHoweverOftenThatBegins() async throws {
    let desk = try await connected()
    let rounds = UsageRounds(every: .seconds(600))
    // The second machine is asked once the first has answered.
    for _ in 0..<2 {
        let next = try await connected()
        let shown = Task { await rounds.watch([desk.1, next.1]) }
        try await wait { next.0.asked == 1 }
        shown.cancel()
        await shown.value
        #expect(desk.0.asked == 1 && next.0.asked == 1)
    }
}

@MainActor
@Test func aMachineIsAskedForItsUsageAgainWhenItIsOld() async throws {
    let (hub, machine) = try await connected()
    let rounds = UsageRounds(every: .milliseconds(20))
    let shown = Task { await rounds.watch([machine]) }
    try await wait { hub.asked >= 3 }
    shown.cancel()
    await shown.value
    let asked = hub.asked
    #expect(asked >= 3)

    // Nobody sees it, until it is seen again.
    try await Task.sleep(for: .milliseconds(100))
    #expect(hub.asked == asked)
    let again = Task { await rounds.watch([machine]) }
    try await wait { hub.asked > asked }
    again.cancel()
    #expect(hub.asked > asked)
}
