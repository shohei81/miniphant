import Foundation
import Testing

@testable import ConnectionRules

/// What the system says about the local network, by hand.
@MainActor
private final class System {
    private(set) var asked: [[String]] = []
    private var now: LocalNetworkAccess
    private var listening: [Int: AsyncStream<LocalNetworkAccess>.Continuation] = [:]

    init(_ now: LocalNetworkAccess) { self.now = now }

    var listeners: Int { listening.count }

    var permission: LocalNetworkPermission {
        LocalNetworkPermission { places in
            AsyncStream { continuation in
                let id = self.asked.count
                self.asked.append(places)
                continuation.onTermination = { _ in
                    Task { @MainActor in self.listening[id] = nil }
                }
                self.listening[id] = continuation
                self.tell(continuation)
            }
        }
    }

    func say(_ access: LocalNetworkAccess) {
        now = access
        listening.values.forEach(tell)
    }

    private func tell(_ continuation: AsyncStream<LocalNetworkAccess>.Continuation) {
        continuation.yield(now)
        if now == .free { continuation.finish() }
    }
}

private struct Unreached: Error {}
private struct Refused: Error {}

/// A machine that is being added.
@MainActor
private final class Adding {
    private(set) var tries = 0
    private(set) var told: [LocalNetworkAccess] = []
    private(set) var task: Task<String, any Error>!

    init(
        _ place: String, _ system: System, patience: Duration = .seconds(60),
        work: @escaping @MainActor (_ attempt: Int) async throws -> String
    ) {
        task = Task {
            try await system.permission.reach(
                { [place] }, patience: patience, unreached: { $0 is Unreached },
                tell: { self.told.append($0) }
            ) {
                self.tries += 1
                return try await work(self.tries)
            }
        }
    }
}

/// Returns once it is so, or gives up after a few seconds.
@MainActor
private func wait(until isSo: () -> Bool) async throws {
    for _ in 0..<500 where !isSo() { try await Task.sleep(for: .milliseconds(10)) }
    try #require(isSo())
}

@MainActor
@Test func theSystemIsNotAskedAboutAMachineThatAnswers() async throws {
    let system = System(.denied)
    let fine = Adding("studio", system) { _ in "studio" }
    #expect(try await fine.task.value == "studio")
    // Nor about one that says no by itself.
    let refused = Adding("studio", system) { _ in throw Refused() }
    await #expect(throws: Refused.self) { try await refused.task.value }
    #expect(system.asked == [])
    #expect(refused.told == [])
}

@MainActor
@Test func aMachineIsAddedOnceTheUserAllowsTheNetwork() async throws {
    let system = System(.asked)
    let adding = Adding("studio", system) { attempt in
        if attempt == 1 { throw Unreached() }
        return "studio"
    }
    try await wait { adding.told == [.asked] }
    #expect(adding.tries == 1)
    system.say(.free)
    #expect(try await adding.task.value == "studio")
    #expect(adding.told == [.asked, .free])
    #expect(system.asked == [["studio"]])
}

@MainActor
@Test func aRefusalIsSaidAndMayBeTakenBack() async throws {
    let system = System(.asked)
    let adding = Adding("studio", system) { attempt in
        if attempt == 1 { throw Unreached() }
        return "studio"
    }
    try await wait { adding.told == [.asked] }
    system.say(.denied)
    try await wait { adding.told == [.asked, .denied] }
    #expect(adding.tries == 1)
    // In the system's settings.
    system.say(.free)
    #expect(try await adding.task.value == "studio")
}

@MainActor
@Test func aMachineThatIsOffIsNotThePermissionsFault() async throws {
    let system = System(.free)
    let adding = Adding("studio", system) { _ in throw Unreached() }
    await #expect(throws: Unreached.self) { try await adding.task.value }
    #expect(adding.told == [])
    #expect(adding.tries == 1)
    // Off, as shows once the network is allowed.
    let asking = System(.asked)
    let later = Adding("studio", asking) { _ in throw Unreached() }
    try await wait { later.told == [.asked] }
    asking.say(.free)
    await #expect(throws: Unreached.self) { try await later.task.value }
    #expect(later.tries == 2)
    #expect(later.told == [.asked, .free])
}

@MainActor
@Test func oneGivenUpIsLeftAloneWhileAnotherWaits() async throws {
    let system = System(.asked)
    func add(_ name: String) -> Adding {
        Adding(name, system) { attempt in
            if attempt == 1 { throw Unreached() }
            return name
        }
    }
    let (first, second) = (add("studio"), add("mini"))
    try await wait { first.told == [.asked] && second.told == [.asked] }
    first.task.cancel()
    await #expect(throws: CancellationError.self) { try await first.task.value }
    try await wait { system.listeners == 1 }
    system.say(.free)
    #expect(try await second.task.value == "mini")
    #expect(first.tries == 1)
    #expect(first.told == [.asked])
}

@MainActor
@Test func workThatKeepsTryingIsAskedAboutMeanwhile() async throws {
    let system = System(.asked)
    var reached: CheckedContinuation<String, any Error>?
    let adding = Adding("studio", system, patience: .zero) { _ in
        try await withCheckedThrowingContinuation { reached = $0 }
    }
    try await wait { adding.told == [.asked] && reached != nil }
    system.say(.free)
    try await wait { adding.told == [.asked, .free] }
    // Its time was over just as the user allowed it.
    let first = reached
    reached = nil
    first?.resume(throwing: Unreached())
    try await wait { reached != nil }
    reached?.resume(returning: "studio")
    #expect(try await adding.task.value == "studio")
    #expect(adding.tries == 2)
}

@MainActor
@Test func aMachineThatIsThereIsTriedAgainOnceTheSystemLetsIt() async throws {
    let system = System(.denied)
    let kept = KeptBack(system.permission)
    let (studio, mini) = (UUID(), UUID())
    var again = 0
    func miss(_ machine: UUID) { kept.missed(machine, at: { ["studio"] }) { again += 1 } }
    miss(studio)
    miss(studio)
    miss(mini)
    try await wait { kept[studio] == .denied && kept[mini] == .denied }
    #expect(system.asked.count == 2)
    // One is reached another way.
    kept.forget(mini)
    #expect(kept[mini] == nil)
    system.say(.free)
    try await wait { kept[studio] == nil }
    #expect(again == 1)
    // It is off after all.
    try await wait { system.listeners == 0 }
    miss(studio)
    try await wait { system.asked.count == 3 && system.listeners == 0 }
    #expect(kept[studio] == nil)
    #expect(again == 1)
}
