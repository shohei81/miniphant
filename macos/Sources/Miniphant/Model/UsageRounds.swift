import Foundation
import HubSession

/// Asks machines what is left of their agents' limits and what was paid: each
/// at once, and again when what it said is `interval` old, however often the
/// asking stops and goes on. For an answer a hub searches the agents' files.
@MainActor
final class UsageRounds {
    private let interval: Duration
    private var asked: [UUID: ContinuousClock.Instant] = [:]

    init(every interval: Duration = .seconds(45)) { self.interval = interval }

    /// Goes on until the task is cancelled.
    func watch(_ machines: [HubSession]) async {
        while let next = machines.map(due).min() {
            guard (try? await Task.sleep(until: next, clock: .continuous)) != nil else { return }
            for machine in machines where due(machine) <= .now {
                await machine.refreshUsage()
                // What it said to a cancelled task is dropped.
                if Task.isCancelled { return }
                asked[machine.id] = .now
            }
        }
    }

    private func due(_ machine: HubSession) -> ContinuousClock.Instant {
        asked[machine.id].map { $0 + interval } ?? .now
    }
}
