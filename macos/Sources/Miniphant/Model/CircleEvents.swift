import Foundation
import HubSession
import MphantFFI

/// What the user's devices tell this one. It comes on the client core's
/// threads and is replayed, in order, on the main actor.
final class CircleEvents: CircleSink {
    enum Event: Sendable {
        case changed
        /// A machine another of them shares, and which one does.
        case came(Enrolled, by: String?)
        case gone([String])
        case removed(by: String?)
        case shutOut(machineId: String, by: String?)
        case asksToJoin(Joining)
        /// What they know of each other could not be kept.
        case unsaved(any Error)
    }

    private let secrets: SecretStore
    private let deliver: @MainActor @Sendable (Event) -> Void

    init(_ secrets: SecretStore, deliver: @escaping @MainActor @Sendable (Event) -> Void) {
        self.secrets = secrets
        self.deliver = deliver
    }

    /// Kept at once: nobody is to hear of what is not.
    func save(state: String) {
        do {
            try secrets.saveCircle(state)
        } catch {
            post(.unsaved(error))
        }
    }

    func changed() { post(.changed) }
    func came(machine: Enrolled, by: String?) { post(.came(machine, by: by)) }
    func gone(machineIds: [String]) { post(.gone(machineIds)) }
    func removed(by: String?) { post(.removed(by: by)) }
    func shutOut(machineId: String, by: String?) { post(.shutOut(machineId: machineId, by: by)) }
    func asksToJoin(join: Joining) { post(.asksToJoin(join)) }

    private func post(_ event: Event) {
        DispatchQueue.main.async { [deliver] in
            MainActor.assumeIsolated { deliver(event) }
        }
    }
}
